//! The parts of `cargo metadata --format-version 1` the policy checks read: the workspace
//! members, the packages built from a path (the members and the component libraries beside
//! the repository), every package's declared dependencies and the resolved dependency graph.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::error::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub id: String,
    pub name: String,
    /// The manifest path relative to the workspace root, with `/` separators; a package built
    /// from a path in a folder beside the root's starts with `../`.
    pub manifest: String,
    /// Built from a path, not taken from a registry or a git repository.
    pub local: bool,
    /// Declared dependencies of every kind (normal, dev and build), by package name.
    pub dependencies: Vec<String>,
    /// The normal ones among them: what the package links at run time.
    pub runtime: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Metadata {
    pub packages: Vec<Package>,
    pub members: BTreeSet<String>,
    /// Resolved edges: package id to the ids it depends on.
    pub graph: BTreeMap<String, Vec<String>>,
    /// Resolved features: package id to the features every member together turns on.
    pub features: BTreeMap<String, Vec<String>>,
}

impl Metadata {
    pub fn parse(json: &str) -> Result<Self, Error> {
        let root: Value =
            serde_json::from_str(json).map_err(|_| Error::Metadata("JSON document"))?;
        let workspace_root = field_str(&root, "workspace_root")?;
        let members = root
            .get("workspace_members")
            .and_then(Value::as_array)
            .ok_or(Error::Metadata("workspace_members"))?
            .iter()
            .map(|id| id.as_str().map(str::to_owned))
            .collect::<Option<BTreeSet<_>>>()
            .ok_or(Error::Metadata("workspace_members"))?;
        let packages = root
            .get("packages")
            .and_then(Value::as_array)
            .ok_or(Error::Metadata("packages"))?
            .iter()
            .map(|package| parse_package(package, workspace_root))
            .collect::<Result<Vec<_>, _>>()?;
        let nodes = root
            .get("resolve")
            .and_then(|resolve| resolve.get("nodes"))
            .and_then(Value::as_array)
            .ok_or(Error::Metadata("resolve.nodes"))?;
        let mut graph = BTreeMap::new();
        let mut features = BTreeMap::new();
        for node in nodes {
            let id = field_str(node, "id")?.to_owned();
            let dependencies = node
                .get("dependencies")
                .and_then(Value::as_array)
                .ok_or(Error::Metadata("resolve.nodes.dependencies"))?
                .iter()
                .map(|id| id.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
                .ok_or(Error::Metadata("resolve.nodes.dependencies"))?;
            let turned_on = node
                .get("features")
                .and_then(Value::as_array)
                .ok_or(Error::Metadata("resolve.nodes.features"))?
                .iter()
                .map(|feature| feature.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
                .ok_or(Error::Metadata("resolve.nodes.features"))?;
            features.insert(id.clone(), turned_on);
            graph.insert(id, dependencies);
        }
        Ok(Self {
            packages,
            members,
            graph,
            features,
        })
    }

    /// The workspace members, sorted by name.
    pub fn member_packages(&self) -> Vec<&Package> {
        let mut members: Vec<&Package> = self
            .packages
            .iter()
            .filter(|package| self.members.contains(&package.id))
            .collect();
        members.sort_by(|left, right| left.name.cmp(&right.name));
        members
    }

    /// The packages built from a path, sorted by name: the workspace members and the component
    /// libraries the root manifest takes from beside the repository.
    pub fn path_packages(&self) -> Vec<&Package> {
        let mut local: Vec<&Package> = self
            .packages
            .iter()
            .filter(|package| package.local)
            .collect();
        local.sort_by(|left, right| left.name.cmp(&right.name));
        local
    }

    /// Whether `package` is a workspace member.
    pub fn is_member(&self, package: &Package) -> bool {
        self.members.contains(&package.id)
    }

    /// The names of every package `id` reaches through the resolved graph, itself excluded.
    pub fn reachable_names(&self, id: &str) -> BTreeSet<String> {
        let mut seen = BTreeSet::new();
        let mut pending = vec![id.to_owned()];
        while let Some(current) = pending.pop() {
            for next in self.graph.get(&current).into_iter().flatten() {
                if next != id && seen.insert(next.clone()) {
                    pending.push(next.clone());
                }
            }
        }
        self.packages
            .iter()
            .filter(|package| seen.contains(&package.id))
            .map(|package| package.name.clone())
            .collect()
    }
}

fn field_str<'a>(value: &'a Value, field: &'static str) -> Result<&'a str, Error> {
    value
        .get(field)
        .and_then(Value::as_str)
        .ok_or(Error::Metadata(field))
}

fn parse_package(package: &Value, workspace_root: &str) -> Result<Package, Error> {
    let declared = package
        .get("dependencies")
        .and_then(Value::as_array)
        .ok_or(Error::Metadata("packages.dependencies"))?;
    let mut dependencies = Vec::new();
    let mut runtime = Vec::new();
    for dependency in declared {
        let name = field_str(dependency, "name")?.to_owned();
        // `kind` is null for a normal dependency, `dev` or `build` otherwise.
        if dependency.get("kind").is_none_or(Value::is_null) {
            runtime.push(name.clone());
        }
        dependencies.push(name);
    }
    // `source` is null for a package built from a path.
    let local = package.get("source").is_none_or(Value::is_null);
    let manifest_path = field_str(package, "manifest_path")?;
    Ok(Package {
        id: field_str(package, "id")?.to_owned(),
        name: field_str(package, "name")?.to_owned(),
        manifest: relative(manifest_path, workspace_root, local),
        local,
        dependencies,
        runtime,
    })
}

/// `path` relative to `root` with `/` separators. Outside `root`, a path package's path in a
/// folder beside it starts with `../`; any other path stays as it is.
fn relative(path: &str, root: &str, local: bool) -> String {
    let path = path.replace('\\', "/");
    let root = root.replace('\\', "/");
    let root = root.trim_end_matches('/');
    let below = |folder: &str| {
        path.strip_prefix(folder)
            .filter(|rest| rest.starts_with('/'))
            .map(|rest| rest.trim_start_matches('/').to_owned())
    };
    if let Some(inside) = below(root) {
        return inside;
    }
    let parent = root.rsplit_once('/').map(|(parent, _)| parent);
    match parent.filter(|_| local).and_then(below) {
        Some(beside) => format!("../{beside}"),
        None => path,
    }
}

#[cfg(test)]
mod tests;
