//! A second window: a tab strip of documents (choose, close, drag or Ctrl+Shift+arrow to
//! move), a virtual list of 100,000 generated rows (several can be selected) and a tree of
//! 1,000 folders of 100 files each, side by side behind a splitter, with GeppUI's public API
//! only. Only the rows on screen are built in a frame; the status line names the last row
//! opened.
use std::cell::RefCell;
use std::rc::Rc;

use geppui::{
    ListRows, ListState, RowHeights, RowKey, RowState, SelectionMode, SplitSize, SplitterState,
    TabItems, TabKey, TabState, TabStripState, TreeHierarchy, TreeNodes, TreeRow, TreeState, list,
    splitter,
    tab_strip, tree,
};
use gpui::{
    AnyElement, App, AppContext, Axis, Bounds, Context, IntoElement, ParentElement, Render,
    SharedString, Styled, TitlebarOptions, Window, WindowBounds, WindowOptions, div, point, px,
    size,
};

/// The open documents, by key: "Documento n".
struct Documents(RefCell<Vec<TabKey>>);

impl TabItems for Documents {
    fn count(&self) -> usize {
        self.0.borrow().len()
    }
    fn key(&self, index: usize) -> TabKey {
        self.0.borrow()[index]
    }
    fn title(&self, index: usize) -> SharedString {
        format!("Documento {}", self.0.borrow()[index]).into()
    }
    fn render(&self, tabs: &[TabState], _: &mut Window, _: &mut App) -> Vec<AnyElement> {
        tabs.iter()
            .map(|tab| {
                div()
                    .child(format!("Documento {}", tab.key))
                    .into_any_element()
            })
            .collect()
    }
}

/// The generated rows: row `i` is "Linha i" with a size derived from it.
struct Generated;

impl ListRows for Generated {
    fn count(&self) -> usize {
        100_000
    }
    fn key(&self, index: usize) -> RowKey {
        index as RowKey
    }
    fn name(&self, index: usize) -> SharedString {
        format!("Linha {index}").into()
    }
    fn render(&self, rows: &[RowState], _: &mut Window, cx: &mut App) -> Vec<AnyElement> {
        let t = geppui::theme(cx);
        rows.iter()
            .map(|row| {
                let size = (row.index * 7919) % 100_000;
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(10.0))
                    .when_selected(row, t)
                    .child(format!("Linha {}", row.index))
                    .child(div().text_color(t.text_muted).child(format!("{size} KB")))
                    .into_any_element()
            })
            .collect()
    }
}

/// 1,000 folders (keys 1..=1000) of 100 files (keys 1_000_000 + folder * 1000 + file).
struct Folders;

const FILE: RowKey = 1_000_000;

impl TreeHierarchy for Folders {
    fn children(&self, parent: Option<RowKey>) -> usize {
        match parent {
            None => 1_000,
            Some(key) if key < FILE => 100,
            Some(_) => 0,
        }
    }
    fn child(&self, parent: Option<RowKey>, index: usize) -> RowKey {
        match parent {
            None => index as RowKey + 1,
            Some(folder) => FILE + folder * 1000 + index as RowKey,
        }
    }
}

impl TreeNodes for Folders {
    fn name(&self, node: RowKey) -> SharedString {
        if node < FILE {
            format!("Pasta {node}").into()
        } else {
            format!("arquivo-{}.txt", node % 1000).into()
        }
    }
    fn render(&self, rows: &[TreeRow], _: &mut Window, cx: &mut App) -> Vec<AnyElement> {
        let t = geppui::theme(cx);
        rows.iter()
            .map(|row| {
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .when_selected(&row.row, t)
                    .child(self.name(row.node))
                    .into_any_element()
            })
            .collect()
    }
}

/// The selected row's look: the accent's soft fill, and its border while the list has the
/// focus.
trait Selected: Styled + Sized {
    fn when_selected(self, row: &RowState, t: geppui::Theme) -> Self {
        let el = if row.selected {
            self.bg(t.accent_soft)
        } else {
            self
        };
        if row.cursor && row.focused {
            el.border_1().border_color(t.ring)
        } else {
            el
        }
    }
}

impl<T: Styled> Selected for T {}

/// The window's view.
struct Lists {
    tabs: TabStripState,
    documents: Rc<Documents>,
    split: SplitterState,
    list: ListState,
    tree: TreeState,
    opened: Rc<RefCell<String>>,
}

impl Render for Lists {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = geppui::theme(cx);
        let (opened_row, opened_file) = (self.opened.clone(), self.opened.clone());
        let view = cx.entity().downgrade();
        let view2 = view.clone();
        let (closed, moved) = (self.documents.clone(), self.documents.clone());
        let tabs_state = self.tabs.clone();
        let documents = tab_strip("documents", &self.tabs, self.documents.clone())
            .name("Documentos")
            .on_close(move |_, index, _, _| {
                closed.0.borrow_mut().remove(index);
                let next = closed.0.borrow().get(index.saturating_sub(1)).copied();
                tabs_state.set_active(next);
            })
            .on_move(move |_, from, to, _, _| {
                let mut keys = moved.0.borrow_mut();
                let key = keys.remove(from);
                keys.insert(to, key);
            })
            .w_full()
            .border_1()
            .border_color(t.border);
        div()
            .size_full()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .bg(t.canvas)
            .text_color(t.text)
            .font_family(geppui::fonts(cx).ui.name.clone())
            .text_size(px(13.0))
            .child(documents)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(
                        list("rows", &self.list, Rc::new(Generated))
                            .name("100.000 linhas")
                            .on_activate(move |_, index, _, cx| {
                                *opened_row.borrow_mut() = format!("Linha {index}");
                                let _ = view.update(cx, |_, cx| cx.notify());
                            })
                            .w(px(self.split.size()))
                            .h_full()
                            .border_1()
                            .border_color(t.border)
                            .bg(t.surface),
                    )
                    .child(
                        splitter("rows-split", &self.split, Axis::Horizontal)
                            .name("Largura da lista"),
                    )
                    .child(
                        tree("files", &self.tree, Rc::new(Folders))
                            .name("Pastas")
                            .on_activate(move |key, _, _, cx| {
                                *opened_file.borrow_mut() = Folders.name(key).to_string();
                                let _ = view2.update(cx, |_, cx| cx.notify());
                            })
                            .flex_1()
                            .h_full()
                            .border_1()
                            .border_color(t.border)
                            .bg(t.surface),
                    ),
            )
            .child(format!(
                "Aberto: {}. Setas, Page Up/Down, Home/End; Shift estende, Ctrl+Espaço marca; \
                 Enter abre; digite o começo de um nome.",
                self.opened.borrow()
            ))
    }
}

/// Opens the lists window.
pub fn open(cx: &mut App) {
    let bounds = Bounds {
        origin: point(px(80.0), px(80.0)),
        size: size(px(900.0), px(560.0)),
    };
    let opened = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("GeppUI consumer: listas".into()),
                ..Default::default()
            }),
            ..Default::default()
        },
        |_, cx| {
            cx.new(|_| Lists {
                tabs: {
                    let tabs = TabStripState::new();
                    tabs.set_active(Some(1));
                    tabs
                },
                documents: Rc::new(Documents(RefCell::new((1..=24).collect()))),
                split: SplitterState::new(SplitSize::new(420.0, 200.0, 640.0).with_default(420.0)),
                list: ListState::new(RowHeights::Uniform(28.0), SelectionMode::Multiple),
                tree: TreeState::new(24.0),
                opened: Rc::new(RefCell::new("nada".to_owned())),
            })
        },
    );
    if let Err(error) = opened {
        eprintln!("the lists window did not open: {error}");
    }
}
