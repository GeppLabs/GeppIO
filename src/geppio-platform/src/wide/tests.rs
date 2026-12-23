use super::WideString;
#[cfg(windows)]
use super::same_name;

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

#[test]
fn wide_strings_end_in_one_nul_and_refuse_interior_nuls() {
    let a = WideString::new("a").unwrap();
    assert_eq!(a.units(), units("a"));
    assert_eq!(a.clone().into_buffer(), vec![97, 0]);
    assert_eq!(WideString::new("a\0"), None);
    assert_eq!(WideString::new("").unwrap().into_buffer(), vec![0]);
    // Dialog text drops a NUL instead of ending early.
    assert_eq!(WideString::lossy("a\0b").into_buffer(), vec![97, 98, 0]);
    assert_eq!(WideString::from_units(&[97, 0, 98]), None);
    assert_eq!(
        WideString::from_units(&[97]).unwrap().into_buffer(),
        vec![97, 0]
    );
}

#[test]
fn wide_paths_end_in_nul_and_refuse_interior_nuls() {
    assert_eq!(WideString::path("C:\\a").unwrap().units(), units("C:\\a"));
    assert_eq!(WideString::path("C:\\a\0b"), None);
    let long = format!("C:\\{}", "a".repeat(300));
    let wide = WideString::path(&long).unwrap();
    assert!(wide.units().starts_with(&units(r"\\?\C:\")));
    assert_eq!(wide.clone().into_buffer().last(), Some(&0));
    // Verbatim input is kept as it is, long or short.
    let verbatim = format!(r"\\?\{long}");
    let wide = WideString::path(&verbatim).unwrap();
    assert_eq!(wide.units().len(), verbatim.encode_utf16().count());
    assert!(!wide.units().starts_with(&units(r"\\?\\\?\")));
    assert_eq!(
        WideString::path(r"\\?\C:\a").unwrap().into_buffer(),
        "\\\\?\\C:\\a\0".encode_utf16().collect::<Vec<_>>()
    );
}

/// Names compare as the file system compares them: ignoring case by the system's ordinal
/// rules, on the raw UTF-16 units.
#[cfg(windows)]
#[test]
fn names_compare_as_the_file_system_does() {
    assert!(same_name(&units("Alvo.TXT"), &units("alvo.txt")));
    assert!(same_name(
        &units("Proj/A\u{e7}\u{e3}o"),
        &units("proj/A\u{c7}\u{c3}O")
    ));
    assert!(!same_name(&units("a.txt"), &units("b.txt")));
    assert!(!same_name(&units("a"), &units("a ")));
    // Two names that differ only by an unpaired surrogate are different names.
    assert!(!same_name(&[0x61, 0xD800], &[0x61, 0xD801]));
    assert!(!same_name(&[0xDC00], &[0xDC01]));
    assert!(same_name(&[0x61, 0xD800], &[0x41, 0xD800]));
    // Sharp s and capital sharp s are different names for the file system.
    assert!(!same_name(&units("\u{df}"), &units("\u{1e9e}")));
}
