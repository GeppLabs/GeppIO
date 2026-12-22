use super::*;

#[test]
fn invalid_specs_are_refused_before_any_call() {
    let environment = vec![("A".to_owned(), "1".to_owned())];
    let spec = |application, directory, cols, rows| PtySpec {
        application,
        arguments: &[],
        environment: &environment,
        directory,
        cols,
        rows,
        ends_with_owner: false,
    };
    let cmd = r"C:\Windows\System32\cmd.exe";
    for (application, directory, cols, rows) in [
        ("cmd.exe", r"C:\", 80, 24),
        (cmd, "relative", 80, 24),
        (cmd, r"C:\", 0, 24),
        (cmd, r"C:\", 80, 0),
        (cmd, r"C:\", 40_000, 24),
        (cmd, r"C:\", 80, 40_000),
        (r#"C:\a"b.exe"#, r"C:\", 80, 24),
    ] {
        assert!(matches!(
            Pty::spawn(&spec(application, directory, cols, rows)),
            Err(ProcessError::Invalid)
        ));
    }
}

#[cfg(windows)]
mod windows {
    use std::io::{Read as _, Write as _};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use super::super::*;
    use crate::process::TERMINATED_EXIT_CODE;
    use crate::tests::{Scratch, host_environment, system32, temp_folder};

    /// `cmd.exe` with `arguments` on a pseudoconsole of `cols` × `rows`, untied from its owner
    /// as the application's terminal is.
    fn cmd(arguments: &[&str], directory: &str, cols: u16, rows: u16) -> Pty {
        shell(arguments, directory, (cols, rows), false)
    }

    fn shell(arguments: &[&str], directory: &str, size: (u16, u16), ends_with_owner: bool) -> Pty {
        Pty::spawn(&PtySpec {
            application: &system32("cmd.exe"),
            arguments,
            environment: &host_environment(),
            directory,
            cols: size.0,
            rows: size.1,
            ends_with_owner,
        })
        .expect("spawn")
    }

    /// How long a text may take to show, on a loaded machine too.
    const SHOWS_WITHIN: Duration = Duration::from_secs(60);

    /// What a thread read of the output, which it reads to its end.
    struct Output {
        bytes: Arc<Mutex<Vec<u8>>>,
        reader: std::thread::JoinHandle<()>,
    }

    impl Output {
        fn so_far(&self) -> String {
            String::from_utf8_lossy(&self.bytes.lock().unwrap()).into_owned()
        }

        /// Waits until `shows` holds of what was read.
        fn wait_until(&self, shows: impl Fn(&str) -> bool) {
            let shown = eventually(SHOWS_WITHIN, || shows(&self.so_far()));
            assert!(shown, "{:?}", self.so_far());
        }

        /// All of it, once it ended.
        fn join(self) -> std::thread::Result<String> {
            let Self { bytes, reader } = self;
            reader.join()?;
            Ok(String::from_utf8_lossy(&bytes.lock().unwrap()).into_owned())
        }
    }

    /// A thread reading the output to its end.
    fn drain(pty: &Pty) -> Output {
        let mut reader = pty.reader().expect("reader");
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let read = bytes.clone();
        let reader = std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                read.lock().unwrap().extend_from_slice(&buf[..n]);
            }
        });
        Output { bytes, reader }
    }

    /// `cmd.exe /c echo geppio` through the pseudoconsole: the output carries "geppio" and the
    /// exit code is 0.
    #[test]
    fn a_command_runs_through_the_pseudoconsole() {
        let pty = cmd(&["/d", "/c", "echo geppio"], &temp_folder(), 80, 24);
        let read = drain(&pty);
        assert!(pty.reader().is_none(), "the reader is handed out once");
        assert_eq!(pty.wait(), Some(0));
        assert_eq!(pty.exit_code(), Some(0));
        pty.release_console();
        let out = read.join().unwrap();
        assert!(out.contains("geppio"), "{out:?}");
        // Closing an ended session is harmless.
        assert_eq!(pty.close(Duration::from_millis(100)), Some(0));
    }

    /// A shell that keeps running ends when the session closes.
    #[test]
    fn closing_ends_a_running_shell() {
        let pty = cmd(&["/d", "/k"], &temp_folder(), 40, 5);
        let read = drain(&pty);
        let mut writer = pty.writer().unwrap();
        writer.write_all(b"echo typed\r").unwrap();
        assert!(pty.resize(60, 10));
        assert!(!pty.resize(0, 10));
        read.wait_until(|out| out.contains("typed"));
        assert_eq!(pty.exit_code(), None, "still running");
        let code = pty.close(Duration::from_secs(3));
        assert!(code.is_some(), "the shell ended");
        drop(writer);
        let out = read.join().unwrap();
        assert!(out.contains("typed"), "{out:?}");
    }

    /// Ctrl+C (`\x03`, "Interromper") interrupts the running command, whatever process group
    /// launched this process, and the shell takes input again.
    #[test]
    fn ctrl_c_interrupts_the_running_command() {
        let pty = cmd(&["/d", "/k"], &temp_folder(), 80, 25);
        let read = drain(&pty);
        let mut writer = pty.writer().unwrap();
        // The address is in what ping prints, not in the command line. It would run for longer
        // than any wait here.
        writer.write_all(b"ping -4 -n 300 localhost\r").unwrap();
        read.wait_until(|out| out.contains("127.0.0.1"));
        writer.write_all(b"\x03").unwrap();
        // The next prompt.
        read.wait_until(|out| {
            let after = out.split_once("^C").map(|(_, after)| after);
            after.is_some_and(|after| after.contains('>'))
        });
        writer.write_all(b"echo after-interrupt\r").unwrap();
        // The command line and its output: the shell read input again.
        read.wait_until(|out| out.matches("after-interrupt").count() >= 2);
        pty.close(Duration::from_secs(2));
        drop(writer);
        let out = read.join().unwrap();
        assert!(out.contains("^C"), "{out:?}");
    }

    /// Whether `path` can be opened while nobody else has it open.
    fn free(path: &str) -> bool {
        use std::os::windows::fs::OpenOptionsExt as _;
        std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(path)
            .is_ok()
    }

    /// Waits up to `limit` for `condition`, checking every 50 ms.
    fn eventually(limit: Duration, condition: impl Fn() -> bool) -> bool {
        let start = std::time::Instant::now();
        while start.elapsed() < limit {
            if condition() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        condition()
    }

    /// A ping whose output goes to `held.txt` in a new scratch folder, started by the shell,
    /// once the redirection is open; the scratch folder, the file's path and the session.
    fn holding_shell(ends_with_owner: bool) -> (Scratch, String, Pty) {
        let scratch = Scratch::new("pty-tree");
        let held = scratch.path("held.txt");
        let pty = shell(
            &["/d", "/c", "ping -n 30 127.0.0.1 > held.txt"],
            &scratch.plain(""),
            (80, 25),
            ends_with_owner,
        );
        assert!(
            eventually(Duration::from_secs(10), || std::fs::metadata(&held).is_ok()
                && !free(&held)),
            "the redirection is open"
        );
        std::thread::sleep(Duration::from_millis(500));
        (scratch, held, pty)
    }

    /// Tied to its owner, terminating the session ends what the shell started, not only the
    /// shell: the ping holding its file ends although the pseudoconsole is still open.
    #[test]
    fn a_shell_that_ends_with_its_owner_takes_what_it_started_along() {
        let (_scratch, held, pty) = holding_shell(true);
        let read = drain(&pty);
        assert!(pty.terminate());
        assert!(
            eventually(Duration::from_secs(5), || free(&held)),
            "no process of the session holds the file"
        );
        pty.close(Duration::from_secs(1));
        drop(pty);
        let _ = read.join();
    }

    /// Untied, as the application's terminal is: terminating ends the shell alone, and what it
    /// started on the console keeps running until the pseudoconsole closes, which ends it.
    #[test]
    fn a_shell_that_does_not_end_with_its_owner_leaves_the_rest_to_its_console() {
        let (_scratch, held, pty) = holding_shell(false);
        let read = drain(&pty);
        assert!(pty.terminate());
        assert_eq!(
            pty.wait(),
            Some(TERMINATED_EXIT_CODE),
            "the shell was terminated"
        );
        std::thread::sleep(Duration::from_millis(500));
        assert!(!free(&held), "the ping it started still runs");
        pty.close(Duration::from_secs(1));
        assert!(
            eventually(Duration::from_secs(10), || free(&held)),
            "closing the pseudoconsole ended its console clients"
        );
        drop(pty);
        let _ = read.join();
    }
}
