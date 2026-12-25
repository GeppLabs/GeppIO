//! The list of projects (`cases/projects.json`): its bounds; files read and written back, or
//! the rule that refuses each; folders inspected and registered one after another, with what each
//! one did and the file the list ends as; and which projects are trusted at a folder as it is now.

use geppio_core::explorer::listing::{Stat, StatKind};
use geppio_core::explorer::store::ExplorerFs;
use geppio_core::explorer::{ExplorerError, FileId};
use geppio_core::projects::codec::{FORMAT, VALUES};
use geppio_core::projects::{
    self, Creator, Folder, Index, IndexError, Inspected, PluginInstallation, ProjectId,
    Registration, Unlisted,
};
use geppio_fs::name::ListedName;
use geppio_fs::path::native as paths;

use crate::common::json::{Json, JsonExt};
use crate::common::{Cases, EXACT, array, count, get, num, object, optional, text};

/// A refusal: a common rule by its description, a rule of the list by its name.
fn refused(error: &IndexError) -> Json {
    let rule = match error {
        IndexError::Format(format) => format.message().to_owned(),
        IndexError::Invalid(invalid) => format!("{invalid:?}"),
        IndexError::Full => "Full".to_owned(),
    };
    object([("refused", rule.into())])
}

/// The case's file: its `text`, or the shared one with each pair of `replace` replaced once.
fn file(cases: &Cases, case: &Json) -> String {
    if let Some(text) = optional(case, "text") {
        return text.to_owned();
    }
    let mut file = cases.shared("file").as_str().expect("a file").to_owned();
    for pair in array(case, "replace") {
        let part = |at: usize| pair.get(at).and_then(Json::as_str).expect("a pair");
        assert!(file.contains(part(0)), "nothing to replace: {}", part(0));
        file = file.replacen(part(0), part(1), 1);
    }
    file
}

#[test]
fn the_bounds_of_the_list_match() {
    let cases = Cases::load("projects");
    let mut golden = cases.golden("limits", EXACT);
    for case in cases.section("limits") {
        let limits = object([
            ("bytes", count(FORMAT.max_bytes)),
            ("projects", count(projects::PROJECTS)),
            ("pathUnits", count(projects::PATH_UNITS)),
            ("chain", count(projects::CHAIN)),
            ("nameUnits", count(projects::NAME_UNITS)),
            ("chosen", count(projects::CHOSEN)),
            ("latestMs", count(projects::LATEST_MS)),
            ("pluginProjects", count(projects::PLUGIN_PROJECTS)),
            ("values", count(VALUES)),
        ]);
        golden.record(&case, limits);
    }
    golden.finish();
}

#[test]
fn files_match() {
    let cases = Cases::load("projects");
    let mut golden = cases.golden("files", EXACT);
    for case in cases.section("files") {
        let result = match Index::read(file(&cases, &case).as_bytes()) {
            Err(error) => refused(&error),
            Ok(index) => {
                let written = index.serialize().expect("a file");
                assert_eq!(Index::read(written.as_bytes()), Ok(index));
                object([("json", written.into())])
            }
        };
        golden.record(&case, result);
    }
    golden.finish();
}

/// The project ids of the cases, by number.
fn id(n: u64) -> ProjectId {
    ProjectId::parse(&format!("00000000-0000-4000-8000-{n:012}")).expect("an id")
}

/// Who registers: a plugin installation, or GeppIO Code when the step names none.
fn creator(step: &Json) -> Creator {
    step.get("plugin").map_or(Creator::GeppioCode, |plugin| {
        let part = |key| text(plugin, key);
        let plugin = PluginInstallation::new(part("publisher"), part("id"), part("installation"));
        Creator::Plugin(plugin.expect("an installation"))
    })
}

/// A disk in memory that has the folder of a case's path and those above it, with the identities
/// of its chain, and nothing else.
struct Disk<'a> {
    path: &'a str,
    chain: &'a str,
}

impl ExplorerFs for Disk<'_> {
    type Dir = ();
    fn lstat(&mut self, path: &str) -> Result<Stat, ExplorerError> {
        let place = paths::ancestors(self.path).position(|(there, _)| there == path);
        let identity = self
            .chain
            .split('/')
            .nth(place.ok_or(ExplorerError::Unavailable)?);
        Ok(Stat {
            kind: StatKind::Directory,
            links: 1,
            identity: identity
                .and_then(FileId::parse)
                .expect("an identity for each folder"),
        })
    }
    fn realpath(&mut self, path: &str) -> Result<String, ExplorerError> {
        Ok(path.to_owned())
    }
    fn open_dir(&mut self, _: &str, _: FileId) -> Result<(), ExplorerError> {
        Err(ExplorerError::Unavailable)
    }
    fn next_entry(&mut self, (): &mut ()) -> Option<Result<ListedName, ExplorerError>> {
        None
    }
}

/// The folder an inspection finds at the path of `place`, where the folders have the identities
/// of its chain.
fn inspected(place: &Json) -> Result<Inspected, Unlisted> {
    let (path, chain) = (text(place, "path"), text(place, "chain"));
    let found = Inspected::inspect(path, &mut Disk { path, chain })?;
    assert_eq!(found.folder().chain(), chain, "one identity for each");
    Ok(found)
}

/// A folder as the results have it, or `null`.
fn place(folder: Option<&Folder>) -> Json {
    folder.map_or(Json::Null, |folder| {
        object([
            ("path", folder.path().into()),
            ("chain", folder.chain().into()),
        ])
    })
}

/// Registers the step's folder, once an inspection gives it, with the projects of `open` in use.
fn register(index: &mut Index, step: &Json) -> Result<Registration, Json> {
    let folder = inspected(step).map_err(|unlisted| match unlisted {
        Unlisted::Inspection(error) => object([("refused", format!("{error:?}").into())]),
        Unlisted::Bounds(invalid) => refused(&IndexError::Invalid(invalid)),
    })?;
    let open = match step.get("open") {
        Some(_) => array(step, "open"),
        None => &[],
    };
    let open: Vec<_> = open
        .iter()
        .map(|n| id(n.as_u64().expect("a number")))
        .collect();
    let new = id(num(step, "id") as u64);
    let now = num(step, "now") as u64;
    let done = index.register(folder, creator(step), &open, new, now);
    done.map_err(|error| refused(&error))
}

#[test]
fn registrations_match() {
    let cases = Cases::load("projects");
    let mut golden = cases.golden("registrations", EXACT);
    for case in cases.section("registrations") {
        let mut index = match get(&case, "start") {
            Json::Null => Index::default(),
            start => Index::read(file(&cases, start).as_bytes()).expect("a list"),
        };
        let mut steps = Vec::new();
        for step in array(&case, "steps") {
            let before = index.clone();
            let step = match register(&mut index, step) {
                Err(refusal) => {
                    assert!(index == before, "a refusal changes nothing");
                    refusal
                }
                Ok(done) => {
                    assert_eq!(done.changed, index != before, "{}", step.stringify());
                    let dropped = done.dropped.iter().map(|id| Json::from(id.as_str()));
                    object([
                        ("id", done.id.as_str().into()),
                        ("added", done.added.into()),
                        ("changed", done.changed.into()),
                        ("previous", place(done.previous.as_ref())),
                        ("trustEnded", done.trust_ended.into()),
                        ("dropped", Json::Array(dropped.collect())),
                    ])
                }
            };
            steps.push(step);
        }
        let written = index.serialize().expect("a file");
        assert_eq!(Index::read(written.as_bytes()), Ok(index));
        let result = object([("steps", Json::Array(steps)), ("json", written.into())]);
        golden.record(&case, result);
    }
    golden.finish();
}

#[test]
fn trust_matches() {
    let cases = Cases::load("projects");
    let mut golden = cases.golden("trust", EXACT);
    for case in cases.section("trust") {
        let index = Index::read(file(&cases, get(&case, "start")).as_bytes()).expect("a list");
        let now = inspected(&case).expect("a folder");
        let trusted = index.projects().iter().filter(|p| p.trusted_at(&now));
        let trusted = trusted.map(|project| Json::from(project.id().as_str()));
        let result = object([("trusted", Json::Array(trusted.collect()))]);
        golden.record(&case, result);
    }
    golden.finish();
}
