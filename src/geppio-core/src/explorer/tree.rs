//! The visible tree: rows with their accessible level, position and set
//! size, the roving focus, the keyboard (Up/Down, Home/End, Left/Right, Enter/Space) and the
//! row indentation. Keys only produce an effect; the host applies it (focus, the session's
//! toggle, or opening a file through the document owner).
//!
//! The rows and the keys stay the reference of the recorded results
//! (`tests/cases/explorer.json`), and the first rows ([`rows_up_to`]) still serve the
//! application's state for its test channel; they no longer drive the application, whose
//! Explorer reads the session by index and takes its keys from the component library's tree.

use super::session::ExplorerSession;
use super::{ExplorerNode, NodeId, NodeKind};

/// One visible row.
#[derive(Clone, Debug, PartialEq)]
pub struct Row<'a> {
    pub node: &'a ExplorerNode,
    /// The root-relative display path joined with `/` (empty for the root): the key of Git
    /// decorations and of the selected item's title.
    pub path: String,
    /// `aria-level`, 1 for the root.
    pub level: usize,
    /// The folder that lists this row.
    pub parent: Option<NodeId>,
    /// `aria-posinset`, from 1.
    pub position: usize,
    /// `aria-setsize`.
    pub count: usize,
}

/// The rows in display order: the root, then each expanded folder's cached children.
pub fn rows(session: &ExplorerSession) -> Vec<Row<'_>> {
    rows_up_to(session, usize::MAX)
}

/// The first `limit` rows of [`rows`], found without walking the rows after them: the walk
/// returns as soon as it holds `limit` rows (shown by reading the walk, not counted).
pub fn rows_up_to(session: &ExplorerSession, limit: usize) -> Vec<Row<'_>> {
    let mut rows = Vec::new();
    if let Some(root) = session.root() {
        let nodes = std::slice::from_ref(root);
        append(session, nodes, 1, None, "", limit, &mut rows);
    }
    rows
}

fn append<'a>(
    session: &'a ExplorerSession,
    nodes: &'a [ExplorerNode],
    level: usize,
    parent: Option<NodeId>,
    prefix: &str,
    limit: usize,
    rows: &mut Vec<Row<'a>>,
) {
    for (index, node) in nodes.iter().enumerate() {
        if rows.len() >= limit {
            return;
        }
        let path = if level == 1 {
            String::new()
        } else if prefix.is_empty() {
            node.name.to_string()
        } else {
            format!("{prefix}/{}", node.name)
        };
        rows.push(Row {
            node,
            path: path.clone(),
            level,
            parent,
            position: index + 1,
            count: nodes.len(),
        });
        if session.is_expanded(node.id) {
            let children = session.children(node.id).unwrap_or_default();
            append(
                session,
                children,
                level + 1,
                Some(node.id),
                &path,
                limit,
                rows,
            );
        }
    }
}

/// The row that takes the tab stop: the session's focus while it is visible, else the first.
pub fn focused(rows: &[Row<'_>], focus: Option<NodeId>) -> Option<NodeId> {
    focus
        .filter(|&id| rows.iter().any(|row| row.node.id == id))
        .or_else(|| rows.first().map(|row| row.node.id))
}

/// The index of the [`focused`] row.
pub fn focused_index(rows: &[Row<'_>], focus: Option<NodeId>) -> Option<usize> {
    let id = focused(rows, focus)?;
    rows.iter().position(|row| row.node.id == id)
}

/// The tree keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Home,
    End,
    Left,
    Right,
    Enter,
    Space,
}

impl Key {
    /// The key for a DOM `KeyboardEvent.key` value, if the tree handles it.
    pub fn parse(key: &str) -> Option<Self> {
        Some(match key {
            "ArrowUp" => Key::Up,
            "ArrowDown" => Key::Down,
            "Home" => Key::Home,
            "End" => Key::End,
            "ArrowLeft" => Key::Left,
            "ArrowRight" => Key::Right,
            "Enter" => Key::Enter,
            " " => Key::Space,
            _ => return None,
        })
    }
}

/// What a key or click asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyEffect {
    /// Nothing (an edge, a leaf without children, or an entry that nothing can be done with).
    None,
    /// Move the roving focus.
    Focus(NodeId),
    /// [`ExplorerSession::toggle`] this folder.
    Toggle(NodeId),
    /// Open this file through the document owner ([`ExplorerSession::open`]).
    Open(NodeId),
}

/// The effect of `key` on the row at `index`. Up/Down clamp at the
/// ends; Left collapses an expanded folder or moves to the parent; Right expands a folder or
/// moves to its first child; Enter/Space [`activate`].
pub fn key(session: &ExplorerSession, rows: &[Row<'_>], index: usize, key: Key) -> KeyEffect {
    let Some(row) = rows.get(index) else {
        return KeyEffect::None;
    };
    let at = |i: usize| {
        rows.get(i)
            .map_or(KeyEffect::None, |row| KeyEffect::Focus(row.node.id))
    };
    let node = row.node;
    let folder = node.kind == NodeKind::Directory;
    match key {
        Key::Down => at((index + 1).min(rows.len() - 1)),
        Key::Up => at(index.saturating_sub(1)),
        Key::Home => at(0),
        Key::End => at(rows.len() - 1),
        Key::Left if folder && session.is_expanded(node.id) => KeyEffect::Toggle(node.id),
        Key::Left => row.parent.map_or(KeyEffect::None, KeyEffect::Focus),
        Key::Right if folder && !session.is_expanded(node.id) => KeyEffect::Toggle(node.id),
        Key::Right if folder => session
            .children(node.id)
            .and_then(<[ExplorerNode]>::first)
            .map_or(KeyEffect::None, |child| KeyEffect::Focus(child.id)),
        Key::Right => KeyEffect::None,
        Key::Enter | Key::Space => activate(node),
    }
}

/// Enter, Space or a click: a folder toggles, a file opens, and a blocked entry or one that
/// the system gives no access to does nothing (the session's `open` ignores it).
pub fn activate(node: &ExplorerNode) -> KeyEffect {
    match node.kind {
        NodeKind::Directory => KeyEffect::Toggle(node.id),
        NodeKind::File => KeyEffect::Open(node.id),
        NodeKind::Blocked | NodeKind::Unavailable => KeyEffect::None,
    }
}

/// The row's left padding in pixels for a tree `width` pixels wide:
/// `min(6 + (level - 1) * 12, max(6, width - 70))`.
pub fn indent(level: usize, width: f64) -> f64 {
    let nested = 6.0 + (level.saturating_sub(1) * 12) as f64;
    nested.min((width - 70.0).max(6.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_folder_and_a_file_do_something() {
        let done = |kind: NodeKind| {
            assert_eq!(NodeKind::parse(kind.as_str()), Some(kind));
            activate(&ExplorerNode {
                id: NodeId(1),
                name: "x".into(),
                kind,
            })
        };
        assert_eq!(done(NodeKind::Directory), KeyEffect::Toggle(NodeId(1)));
        assert_eq!(done(NodeKind::File), KeyEffect::Open(NodeId(1)));
        for kind in [NodeKind::Blocked, NodeKind::Unavailable] {
            assert_eq!(done(kind), KeyEffect::None);
        }
    }

    #[test]
    fn indentation_is_capped_by_the_width() {
        assert_eq!(indent(1, 300.0), 6.0);
        assert_eq!(indent(3, 300.0), 30.0);
        assert_eq!(indent(30, 300.0), 230.0);
        assert_eq!(indent(3, 50.0), 6.0);
        assert_eq!(Key::parse(" "), Some(Key::Space));
        assert_eq!(Key::parse("F2"), None);
    }
}
