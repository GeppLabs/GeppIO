use super::super::projects::*;
use super::messages;

const HOST: &str = "src/geppio-plugin-host/src/broker/mod.rs";

fn refused(path: &str, line: usize, what: &str) -> String {
    format!(
        "{path}: line {line}: {what}: only `src/geppio/src/projects_fs.rs` reads and writes the \
         list of projects, which holds absolute paths (docs/architecture/security.md)"
    )
}

#[test]
fn only_its_module_names_the_file_of_the_project_list() {
    let source = "use geppio_fs::ProfileFile;\n\nfn f(p: &Profile) {\n    \
                  p.read(ProfileFile::Projects, 1);\n}\n";
    for path in [
        HOST,
        "src/geppio-plugin-engine/src/instance.rs",
        "src/geppio-core/src/projects/mod.rs",
        "src/geppio/src/workspace_fs.rs",
        "src/geppio/src/projects_fsx.rs",
    ] {
        assert_eq!(
            messages(&check_project_list(path, source)),
            [refused(path, 4, "`Projects` beside `ProfileFile`")]
        );
    }
    let renamed = "use geppio_fs::ProfileFile::{self as File, Projects};\n";
    assert_eq!(check_project_list(HOST, renamed).len(), 1);
    for path in [
        "src/geppio-fs/src/profile/layout.rs",
        "src/geppio/src/projects_fs.rs",
        "src/geppio/src/projects_fs/tests.rs",
    ] {
        assert!(check_project_list(path, source).is_empty(), "{path}");
    }
}

/// Whoever goes through every file of the data folder, or joins the name to its path, has the
/// list too.
#[test]
fn all_the_files_together_and_the_name_in_a_string_are_refused() {
    let all = "fn f() {\n    for file in ProfileFile::ALL {}\n}\n";
    let name = concat!("projects", ".json");
    assert_eq!(
        messages(&check_project_list(HOST, all)),
        [refused(HOST, 2, "`ALL` beside `ProfileFile`")]
    );
    for text in [
        format!("{name:?}"),
        format!("r#{:?}#", format!("folder\\{name}")),
    ] {
        let joined = format!("// {name}\nlet file =\n    folder.join({text});\n");
        assert_eq!(
            messages(&check_project_list(HOST, &joined)),
            [refused(HOST, 3, &format!("{name:?}"))]
        );
    }
}

#[test]
fn another_file_of_the_data_folder_and_another_projects_pass() {
    for source in [
        "p.read(ProfileFile::PluginGrants, 1); // never ProfileFile::Projects\n",
        "let p: Projects = Projects::new(); let s = \"ProfileFile::Projects\";\n",
        "for kind in Kind::ALL {} // ProfileFile::ALL\n",
        "let file = \"project.json\";\n",
    ] {
        let found = check_project_list("src/geppio-plugin-host/src/lib.rs", source);
        assert!(found.is_empty(), "{source}");
    }
}
