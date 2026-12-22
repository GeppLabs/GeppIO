use super::command::{EnvironmentBlock, command_line, quote_argument};
use super::*;

fn env(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

#[test]
fn arguments_are_quoted_for_command_line_to_argv() {
    assert_eq!(quote_argument("-NoLogo"), "-NoLogo");
    assert_eq!(quote_argument(""), "\"\"");
    assert_eq!(quote_argument("a b"), "\"a b\"");
    assert_eq!(quote_argument(r"a\b"), r"a\b");
    assert_eq!(quote_argument(r#"a"b"#), r#""a\"b""#);
    assert_eq!(quote_argument(r#"a\"b"#), r#""a\\\"b""#);
    assert_eq!(quote_argument(r"a b\"), r#""a b\\""#);
    assert_eq!(quote_argument(r"a\\b c"), r#""a\\b c""#);
    assert_eq!(
        command_line(
            r"C:\Program Files\PowerShell\7\pwsh.exe",
            &[
                "-NoLogo",
                "-Command",
                "try { Write-Output 'x' } catch { exit 1 }"
            ]
        )
        .unwrap(),
        "\"C:\\Program Files\\PowerShell\\7\\pwsh.exe\" -NoLogo -Command \"try { Write-Output 'x' } catch { exit 1 }\""
    );
    assert_eq!(
        command_line(r"C:\Windows\cmd.exe", &["/c", "echo geppio"]).unwrap(),
        r#"C:\Windows\cmd.exe /c "echo geppio""#
    );
    // Only absolute drive paths without quotes are programs.
    assert_eq!(command_line("pwsh.exe", &[]), None);
    assert_eq!(command_line(r#"C:\a"b.exe"#, &[]), None);
    assert_eq!(command_line(r"\\server\share\x.exe", &[]), None);
}

#[test]
fn environment_blocks_are_sorted_deduplicated_and_checked() {
    let block = EnvironmentBlock::new(&env(&[("b", "2"), ("A", "1"), ("B", "3")])).unwrap();
    assert_eq!(String::from_utf16(block.units()).unwrap(), "A=1\0b=2\0\0");
    assert_eq!(EnvironmentBlock::new(&[]).unwrap().units(), [0, 0]);
    // The hidden drive variables and any other name holding `=` are refused.
    for bad in [
        ("", "x"),
        ("A=B", "x"),
        ("=C:", r"C:\x"),
        ("=", "x"),
        ("A\0", "x"),
        ("A", "x\0"),
    ] {
        assert_eq!(EnvironmentBlock::new(&env(&[bad])), None, "{bad:?}");
    }
    // A replacement placed first wins over a Unicode case collision.
    let block = EnvironmentBlock::new(&env(&[
        ("PSModulePath", "safe"),
        ("PſModulePath", "project"),
    ]))
    .unwrap();
    assert_eq!(
        String::from_utf16(block.units()).unwrap(),
        "PSModulePath=safe\0\0"
    );
    assert_eq!(environment_key("PſModulePath"), "PSMODULEPATH");
}

#[test]
fn invalid_children_are_refused_before_any_call() {
    let good = env(&[("A", "1")]);
    let bad = env(&[("A=B", "1")]);
    let cmd = r"C:\Windows\System32\cmd.exe";
    type Case<'a> = (&'a str, &'a [&'a str], &'a str, &'a [(String, String)]);
    let cases: [Case<'_>; 9] = [
        ("cmd.exe", &[], r"C:\", &good),
        (r"C:\tools\build.bat", &[], r"C:\", &good),
        (r"C:\tools\build.CMD", &[], r"C:\", &good),
        (r"C:\tools\program", &[], r"C:\", &good),
        (cmd, &[], "relative", &good),
        (r#"C:\a"b.exe"#, &[], r"C:\", &good),
        (cmd, &["a\0b"], r"C:\", &good),
        (cmd, &[], "C:\\x\0", &good),
        (cmd, &[], r"C:\", &bad),
    ];
    for (application, arguments, directory, environment) in cases {
        let spec = ChildSpec {
            application,
            arguments,
            environment,
            directory,
            ends_with_owner: true,
            memory: None,
        };
        assert!(matches!(Child::spawn(&spec), Err(ProcessError::Invalid)));
    }
}

#[cfg(windows)]
mod windows {
    use std::io::Write as _;
    use std::os::windows::io::{AsHandle as _, OwnedHandle};
    use std::sync::mpsc;
    use std::time::Duration;

    use super::super::job::Job;
    use super::super::spawn::{
        CREATE_NO_WINDOW, Startup, Suspended, inheritable, pipe, start_suspended,
    };
    use super::super::*;
    use crate::pty::{Pty, PtySpec};
    use crate::tests::{host_environment, system32, temp_folder};

    /// A thread reading `reader` to its end; the receiver gets what it read then.
    fn read_to_end(mut reader: impl std::io::Read + Send + 'static) -> mpsc::Receiver<Vec<u8>> {
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let mut out = Vec::new();
            let _ = reader.read_to_end(&mut out);
            let _ = sender.send(out);
        });
        receiver
    }

    fn child(application: &str, arguments: &[&str], ends_with_owner: bool) -> Child {
        Child::spawn(&ChildSpec {
            application,
            arguments,
            environment: &host_environment(),
            directory: &temp_folder(),
            ends_with_owner,
            memory: None,
        })
        .expect("spawn")
    }

    const MIB: usize = 1024 * 1024;

    /// The arguments of a PowerShell that asks for `size` bytes at once: it exits with 7 when
    /// it gets them, with 3 when it does not.
    fn asking(size: usize) -> [String; 4] {
        let ask = format!("try {{ $b = [byte[]]::new({size}); exit 7 }} catch {{ exit 3 }}");
        ["-NoProfile", "-NonInteractive", "-Command", &ask].map(str::to_owned)
    }

    /// Runs `application` with a bound on its memory to its end: its exit code, and whether it
    /// was refused memory.
    fn bounded(
        application: &str,
        arguments: &[String],
        ends_with_owner: bool,
        memory: Option<usize>,
    ) -> (i32, bool) {
        let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
        let mut child = Child::spawn(&ChildSpec {
            application,
            arguments: &arguments,
            environment: &host_environment(),
            directory: &temp_folder(),
            ends_with_owner,
            memory,
        })
        .expect("spawn");
        drop(child.take_input());
        let output = read_to_end(child.take_output().expect("output"));
        let errors = read_to_end(child.take_errors().expect("errors"));
        for pipe in [output, errors] {
            if pipe.recv_timeout(Duration::from_secs(60)).is_err() {
                child.terminate();
                panic!("{application} still runs after a minute");
            }
        }
        let code = child.wait().expect("exit code");
        (code, child.memory_refused().expect("peak"))
    }

    fn powershell() -> String {
        system32(r"WindowsPowerShell\v1.0\powershell.exe")
    }

    /// A request past the bound fails in the process that makes it, and the child says so
    /// afterwards, in the job of a read (which ends with its owner) and in the write's.
    #[test]
    fn a_request_over_the_memory_bound_is_refused_and_told() {
        for ends_with_owner in [true, false] {
            let ended = bounded(
                &powershell(),
                &asking(1024 * MIB),
                ends_with_owner,
                Some(512 * MIB),
            );
            assert_eq!(ended, (3, true), "{ends_with_owner}");
        }
    }

    /// Under its bound, or without one, a process gets what it asks for.
    #[test]
    fn a_process_under_its_memory_bound_is_not_touched() {
        for memory in [Some(512 * MIB), None] {
            let ended = bounded(&powershell(), &asking(64 * MIB), true, memory);
            assert_eq!(ended, (7, false), "{memory:?}");
        }
    }

    /// What a child's own child asks for counts, and the refusal is told whatever the exit code
    /// of the child: here 0.
    #[test]
    fn a_memory_bound_covers_what_a_child_starts() {
        let mut arguments = ["/d", "/c"].map(str::to_owned).to_vec();
        arguments.push(powershell());
        arguments.extend(asking(1024 * MIB));
        arguments.extend(["&", "exit", "0"].map(str::to_owned));
        let ended = bounded(&system32("cmd.exe"), &arguments, true, Some(512 * MIB));
        assert_eq!(ended, (0, true));
    }

    /// A bound the system does not take (`ERROR_INVALID_PARAMETER`) is an error, not a child
    /// without one: the job is made, with its limits, before the process.
    #[test]
    fn a_memory_bound_the_system_does_not_take_is_an_error() {
        let started = Child::spawn(&ChildSpec {
            application: &system32("cmd.exe"),
            arguments: &["/d", "/c", "exit 0"],
            environment: &host_environment(),
            directory: &temp_folder(),
            ends_with_owner: true,
            memory: Some(0),
        });
        assert_eq!(started.err(), Some(ProcessError::Os(87)));
    }

    /// A pipe whose write end is inheritable: a marker that any child inheriting every
    /// inheritable handle holds open.
    fn marker() -> (std::fs::File, OwnedHandle) {
        let (read, write) = pipe().expect("pipe");
        inheritable(write.as_handle()).expect("inheritable");
        (std::fs::File::from(read), write)
    }

    /// `ping` started suspended with piped streams: the start and this process's end of its
    /// output, which only the suspended process holds open.
    fn suspended_ping() -> (Suspended, std::fs::File) {
        let prepared = prepare(
            &system32("PING.EXE"),
            &["-n", "30", "127.0.0.1"],
            &host_environment(),
            &temp_folder(),
        )
        .expect("prepare");
        let (input, _input_write) = pipe().expect("pipe");
        let (output_read, output) = pipe().expect("pipe");
        let (_errors_read, errors) = pipe().expect("pipe");
        for end in [&input, &output, &errors] {
            inheritable(end.as_handle()).expect("inheritable");
        }
        let streams = [input.as_handle(), output.as_handle(), errors.as_handle()];
        let suspended =
            start_suspended(prepared, Startup::Streams(streams), CREATE_NO_WINDOW).expect("start");
        (suspended, std::fs::File::from(output_read))
    }

    /// A start dropped before it was resumed is terminated, not left suspended.
    #[test]
    fn a_start_dropped_before_it_ran_is_terminated() {
        let (suspended, output) = suspended_ping();
        let ended = read_to_end(output);
        assert!(
            ended.recv_timeout(Duration::from_millis(300)).is_err(),
            "the suspended process holds its output"
        );
        drop(suspended);
        assert!(
            ended.recv_timeout(Duration::from_secs(10)).is_ok(),
            "dropping the start terminated the process"
        );
    }

    /// A start that cannot join its job is terminated before it ran, and the error says that
    /// it could be. The system refuses the job: it already holds another process, and the
    /// start is already in a job outside its hierarchy.
    #[test]
    fn a_start_that_cannot_join_its_job_is_terminated() {
        let (holder, _holder_output) = suspended_ping();
        let occupied = Job::new(0).expect("job");
        occupied
            .assign(holder.process().expect("held"))
            .expect("assign");
        let (suspended, output) = suspended_ping();
        let first = Job::new(0).expect("job");
        first
            .assign(suspended.process().expect("held"))
            .expect("assign");
        let ended = read_to_end(output);
        let result = suspended.run_in(&occupied);
        assert!(matches!(result, Err(ProcessError::Os(_))), "{result:?}");
        assert!(
            ended.recv_timeout(Duration::from_secs(10)).is_ok(),
            "the process that never ran is gone"
        );
        drop(holder);
    }

    #[test]
    fn a_child_reads_its_input_and_reports_its_output_and_exit_code() {
        let mut sort = child(&system32("sort.exe"), &[], true);
        let mut input = sort.take_input().expect("input");
        let output = read_to_end(sort.take_output().expect("output"));
        assert!(
            sort.take_output().is_none(),
            "the output is handed out once"
        );
        input.write_all(b"b\r\na\r\n").unwrap();
        drop(input);
        let out = output
            .recv_timeout(Duration::from_secs(10))
            .expect("output");
        assert_eq!(String::from_utf8_lossy(&out), "a\r\nb\r\n");
        assert_eq!(sort.wait(), Ok(0));
        let exit = child(&system32("cmd.exe"), &["/d", "/c", "exit 3"], true);
        assert_eq!(exit.wait(), Ok(3));
        assert_eq!(exit.try_wait(), Ok(Some(3)));
    }

    /// Ending the job ends the whole tree: a grandchild holding the output pipe goes too, so
    /// the pipe closes, which ending the direct child alone would not do. This holds for a
    /// tree that does not end with its owner too (its job is only ended explicitly).
    #[test]
    fn terminating_a_child_ends_its_grandchild() {
        for ends_with_owner in [true, false] {
            let mut tree = child(
                &system32("cmd.exe"),
                &["/d", "/c", "ping -n 30 127.0.0.1"],
                ends_with_owner,
            );
            let output = read_to_end(tree.take_output().expect("output"));
            std::thread::sleep(Duration::from_millis(500));
            assert!(tree.terminate());
            assert_eq!(tree.wait(), Ok(TERMINATED_EXIT_CODE));
            assert!(
                output.recv_timeout(Duration::from_secs(10)).is_ok(),
                "the pipe closed: no member of the tree survived ({ends_with_owner})"
            );
        }
    }

    /// Not ending with its owner, the tree outlives its `Child` (an operation that must finish
    /// on its own); the short ping then ends by itself.
    #[test]
    fn a_tree_that_does_not_end_with_its_owner_outlives_its_child() {
        let mut tree = child(
            &system32("cmd.exe"),
            &["/d", "/c", "ping -n 3 127.0.0.1"],
            false,
        );
        let output = read_to_end(tree.take_output().expect("output"));
        drop(tree);
        assert!(
            output.recv_timeout(Duration::from_millis(500)).is_err(),
            "the tree still runs"
        );
        assert!(output.recv_timeout(Duration::from_secs(10)).is_ok());
    }

    /// Ending with its owner, dropping the child ends the tree it started.
    #[test]
    fn a_tree_that_ends_with_its_owner_ends_when_its_child_is_dropped() {
        let mut tree = child(
            &system32("cmd.exe"),
            &["/d", "/c", "ping -n 30 127.0.0.1"],
            true,
        );
        let output = read_to_end(tree.take_output().expect("output"));
        std::thread::sleep(Duration::from_millis(500));
        drop(tree);
        assert!(
            output.recv_timeout(Duration::from_secs(10)).is_ok(),
            "the pipe closed: no member of the tree survived"
        );
    }

    /// A child sees no handle it was not given: an inheritable marker in this process stays
    /// with this process. A start that inherits every inheritable handle (the control) keeps
    /// the marker open while it runs; the children started here do not.
    #[test]
    fn children_inherit_no_handle_they_were_not_given() {
        let ping = system32("PING.EXE");
        let (reader, writer) = marker();
        let mut control = std::process::Command::new(&ping)
            .args(["-n", "8", "127.0.0.1"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("control");
        drop(writer);
        let ended = read_to_end(reader);
        assert!(
            ended.recv_timeout(Duration::from_secs(1)).is_err(),
            "the control child holds the marker"
        );
        let _ = control.kill();
        let _ = control.wait();
        assert!(ended.recv_timeout(Duration::from_secs(10)).is_ok());

        // A child with piped streams.
        let (reader, writer) = marker();
        let pinging = child(&ping, &["-n", "8", "127.0.0.1"], true);
        drop(writer);
        let ended = read_to_end(reader);
        assert!(
            ended.recv_timeout(Duration::from_secs(3)).is_ok(),
            "the child holds no copy of the marker"
        );
        assert_eq!(pinging.try_wait(), Ok(None), "the child still runs");
        assert!(pinging.terminate());

        // The terminal's shell, whether or not it ends with its owner.
        for ends_with_owner in [false, true] {
            let (reader, writer) = marker();
            let pty = Pty::spawn(&PtySpec {
                application: &system32("cmd.exe"),
                arguments: &["/d", "/k"],
                environment: &host_environment(),
                directory: &temp_folder(),
                cols: 80,
                rows: 25,
                ends_with_owner,
            })
            .expect("pty");
            let output = read_to_end(pty.reader().expect("reader"));
            drop(writer);
            let ended = read_to_end(reader);
            assert!(
                ended.recv_timeout(Duration::from_secs(3)).is_ok(),
                "the shell holds no copy of the marker ({ends_with_owner})"
            );
            assert_eq!(pty.exit_code(), None, "the shell still runs");
            assert!(pty.close(Duration::from_secs(3)).is_some());
            assert!(output.recv_timeout(Duration::from_secs(10)).is_ok());
        }
    }
}
