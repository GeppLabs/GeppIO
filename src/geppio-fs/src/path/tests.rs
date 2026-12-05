use super::*;

fn abs(text: &str) -> AbsPath {
    AbsPath::parse(text).unwrap_or_else(|e| panic!("{text}: {e:?}"))
}

#[test]
fn drive_and_network_paths_are_accepted_as_written() {
    for text in [
        r"C:\",
        r"c:\a",
        r"C:\Users\RUNNER~1\AppData\Local\Temp",
        r"C:\a\..cache\b",
        r"\\server\share",
        r"\\server\share\a\b",
        r"D:\café 😀",
        // Existing folders keep the shown rule's device names: ordinary names in verbatim form.
        r"C:\Users\com0\proj",
        r"C:\x\conin$\con .txt",
    ] {
        assert_eq!(abs(text).as_str(), text);
    }
}

#[test]
fn other_forms_are_refused() {
    for text in [
        "",
        "relative",
        r"a\b",
        "C:",
        "C:a",
        r"\a",
        "C:/a",
        r"C:\a/b",
        r"C:\a\",
        r"C:\a\\b",
        r"C:\a\.",
        r"C:\a\..\b",
        r"C:\a\nul",
        r"C:\a\b.",
        r"C:\a\b ",
        r"C:\a:stream",
        r"C:\a\b?",
        "C:\\a\0",
        r"\\?\C:\a",
        r"\\.\pipe\x",
        r"\??\C:\a",
        r"\\?\UNC\server\share",
        r"\\server",
        r"\\server\",
        r"\\server\share\",
        r"\\server\\share",
        r"1:\a",
    ] {
        assert_eq!(AbsPath::parse(text), Err(FsError::Path), "{text:?}");
    }
    let long = format!(r"C:\{}", ["a"; MAX_UNITS / 2].join(r"\"));
    assert_eq!(AbsPath::parse(&long), Err(FsError::Path));
}

#[test]
fn system_paths_may_end_in_one_separator() {
    let temp = AbsPath::from_path(Path::new(r"C:\Temp\")).unwrap();
    assert_eq!(temp.as_str(), r"C:\Temp");
    assert_eq!(
        AbsPath::from_path(Path::new(r"C:\")).unwrap().as_str(),
        r"C:\"
    );
    assert!(AbsPath::from_path(Path::new(r"C:\Temp\\")).is_err());
    assert!(AbsPath::from_path(Path::new("Temp")).is_err());
}

#[test]
fn verbatim_spellings_reach_the_system_as_written() {
    assert_eq!(abs(r"C:\a\b").verbatim(), r"\\?\C:\a\b");
    assert_eq!(abs(r"C:\").verbatim(), r"\\?\C:\");
    assert_eq!(abs(r"\\srv\sh\a").verbatim(), r"\\?\UNC\srv\sh\a");
}

#[test]
fn parents_names_and_joins_walk_the_components() {
    let path = abs(r"C:\a\b");
    assert_eq!(path.name(), Some("b"));
    assert_eq!(path.root(), r"C:\");
    let walk: Vec<String> = path.ancestors().map(|p| p.as_str().to_owned()).collect();
    assert_eq!(walk, [r"C:\a\b", r"C:\a", r"C:\"]);
    assert_eq!(abs(r"C:\").parent(), None);
    assert_eq!(abs(r"C:\").name(), None);
    let share = abs(r"\\srv\sh\a");
    assert_eq!(share.root(), r"\\srv\sh");
    assert_eq!(share.parent().unwrap().as_str(), r"\\srv\sh");
    assert!(share.parent().unwrap().is_root());
    let name = FileName::new("c.txt").unwrap();
    assert_eq!(path.join(&name).unwrap().as_str(), r"C:\a\b\c.txt");
    assert_eq!(abs(r"C:\").join(&name).unwrap().as_str(), r"C:\c.txt");
    let relative = RelPath::parse("x/y\\z.png").unwrap();
    assert_eq!(
        path.join_all(&relative).unwrap().as_str(),
        r"C:\a\b\x\y\z.png"
    );
    assert_eq!(path.components().collect::<Vec<_>>(), ["a", "b"]);
}

#[test]
fn within_compares_spellings_by_component() {
    let base = abs(r"C:\Users\x\AppData\Roaming");
    assert!(abs(r"c:\users\X\appdata\roaming").within(&base));
    assert!(abs(r"C:\Users\x\AppData\Roaming\geppio\a").within(&base));
    assert!(!abs(r"C:\Users\x\AppData\Roaming2").within(&base));
    assert!(!abs(r"C:\Users\x\AppData").within(&base));
    assert!(!abs(r"D:\Users\x\AppData\Roaming").within(&base));
}

#[test]
fn relative_paths_are_file_names() {
    let path = RelPath::parse(r"captures\a\1.png").unwrap();
    assert_eq!(path.last().as_str(), "1.png");
    assert_eq!(
        path.folders()
            .iter()
            .map(FileName::as_str)
            .collect::<Vec<_>>(),
        ["captures", "a"]
    );
    assert_eq!(
        RelPath::single(FileName::new("a").unwrap()).names().count(),
        1
    );
    for text in [
        "",
        "/a",
        "a/",
        "a//b",
        "../a",
        "a/./b",
        "C:/a",
        "a/nul.png",
        "a/b:c",
        "a/FILE~1",
    ] {
        assert!(RelPath::parse(text).is_err(), "{text:?}");
    }
    let deep = vec!["a"; MAX_DEPTH + 1].join("/");
    assert_eq!(RelPath::parse(&deep), Err(FsError::Path));
    assert!(RelPath::parse(&vec!["a"; MAX_DEPTH].join("/")).is_ok());
    assert_eq!(RelPath::new(Vec::new()), Err(FsError::Path));
}
