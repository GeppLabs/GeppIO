//! A folder that another program makes a junction in its place, as the tests of the Git panel,
//! the Explorer and the search need one.

/// Another program that made the empty folder `path` a junction to `target` in its place, where it
/// stays the same object of the disk, and that keeps it open until this is dropped: meanwhile a
/// listing of the folder it is in can still call it a folder.
pub(crate) struct InPlace(std::process::Child);

const IN_PLACE: &str = r#"
$ErrorActionPreference = 'Stop'
$disk = Add-Type -PassThru -Namespace GeppIO -Name Disk -MemberDefinition '
[DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
public static extern Microsoft.Win32.SafeHandles.SafeFileHandle CreateFileW(string name,
    uint access, uint share, IntPtr security, uint creation, uint flags, IntPtr template);
[DllImport("kernel32.dll", SetLastError = true)]
public static extern bool DeviceIoControl(Microsoft.Win32.SafeHandles.SafeFileHandle file,
    uint code, byte[] input, int size, IntPtr output, int room, out int written, IntPtr later);'
$none = [IntPtr]::Zero
$file = $disk::CreateFileW($env:JUNCTION, 0x40000000, 7, $none, 3, 0x02200000, $none)
$name = [Text.Encoding]::Unicode.GetBytes('\??\' + $env:TARGET)
$data = [BitConverter]::GetBytes(0xA0000003)
foreach ($n in ($name.Length + 12), 0, 0, $name.Length, ($name.Length + 2), 0) {
    $data += [BitConverter]::GetBytes([uint16]$n)
}
$data += $name + [byte[]](0, 0, 0, 0)
$written = 0
'set: ' + $disk::DeviceIoControl($file, 0x900A4, $data, $data.Length, $none, 0, [ref]$written, $none)
[void][Console]::In.ReadLine()
$file.Close()
"#;

pub(crate) fn in_place(path: &str, target: &str) -> InPlace {
    use std::io::BufRead as _;
    let mut program = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", IN_PLACE])
        .envs([("JUNCTION", path), ("TARGET", target)])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut said = String::new();
    let mut answers = std::io::BufReader::new(program.stdout.as_mut().unwrap());
    answers.read_line(&mut said).unwrap();
    let held = InPlace(program);
    assert_eq!(
        said.trim_end(),
        "set: True",
        "a junction in the place of {path}"
    );
    held
}

impl Drop for InPlace {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        let _ = self.0.wait();
    }
}
