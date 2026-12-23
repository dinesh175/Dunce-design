//! Grid flow, the accessibility checker, bulk rename and the commands that used to be
//! shortcuts only, driven through the real window.

use super::*;
use crate::panels::menus::{palette_entries, run, Action};
use desigma_doc::{FrameProps, Node, Rect as DRect, Sizing, TextProps};

/// A white 400 x 300 frame named "Grid" holding `n` 50 x 40 rectangles, selected.
fn frame_with(n: usize) -> (Sim, NodeId) {
    let mut s = Sim::new();
    let app = &mut s.shell.app;
    let page = app.page;
    let id = app.doc.alloc_id();
    let mut f = Node::frame(id, DRect::new(0.0, 0.0, 400.0, 300.0));
    f.name = "Grid".into();
    f.kind = NodeKind::Frame(FrameProps::default());
    let f = app.doc.insert(page, f).unwrap();
    for i in 0..n {
        let r = app.doc.alloc_id();
        let mut r = Node::rectangle(r, DRect::new(10.0 * i as f32, 0.0, 50.0, 40.0));
        r.name = format!("Cell {i}");
        app.doc.insert(f, r).unwrap();
    }
    app.selection = vec![f];
    s.frame(vec![]);
    s.frame(vec![]);
    (s, f)
}

fn origin(s: &Sim, id: NodeId) -> (f32, f32) {
    let n = s.app().doc.get(id).unwrap();
    (n.transform.tx, n.transform.ty)
}

#[test]
fn grid_flow_from_the_inspector_lays_out_cells_and_undoes() {
    let (mut s, f) = frame_with(5);
    s.click(s.rect_of("flow:grid").center());
    let al = s.app().doc.get(f).unwrap().kind.frame_props().unwrap().auto_layout.unwrap();
    assert_eq!(al.columns, Some(2));
    assert_eq!(al.item_spacing, al.counter_spacing);
    let kids = s.app().doc.get(f).unwrap().children.clone();
    let (x0, y0) = origin(&s, kids[0]);
    assert_eq!(origin(&s, kids[1]), (x0 + 50.0 + al.item_spacing, y0));
    assert_eq!(origin(&s, kids[2]), (x0, y0 + 40.0 + al.counter_spacing));

    // the Columns field
    s.frame(vec![]);
    s.click(s.rect_of("al-columns").center());
    s.cmd_key(Key::A);
    s.type_text("3");
    s.key(Key::Enter);
    s.frame(vec![]);
    assert_eq!(s.app().doc.get(f).unwrap().kind.frame_props().unwrap().auto_layout.unwrap().columns, Some(3));
    assert_eq!(origin(&s, kids[2]).1, y0);
    assert_eq!(origin(&s, kids[3]), (x0, y0 + 40.0 + al.counter_spacing));

    // back to a row: no trace of the grid
    s.click(s.rect_of("flow:horizontal").center());
    let al = s.app().doc.get(f).unwrap().kind.frame_props().unwrap().auto_layout.unwrap();
    assert!(al.columns.is_none() && !al.wrap);
    for _ in 0..3 {
        s.cmd_key(Key::Z);
    }
    assert!(s.app().doc.get(f).unwrap().kind.frame_props().unwrap().auto_layout.is_none());
}

#[test]
fn a_grid_file_keeps_its_columns_when_saved() {
    let (mut s, f) = frame_with(3);
    s.click(s.rect_of("flow:grid").center());
    let json = s.app().doc.to_json().unwrap();
    let back = desigma_doc::Document::from_json(&json).unwrap();
    assert_eq!(back.get(f).unwrap().kind.frame_props().unwrap().auto_layout.unwrap().columns, Some(2));
}

#[test]
fn dragging_in_a_grid_finds_the_slot_by_row_and_column() {
    let (mut s, f) = frame_with(4);
    s.click(s.rect_of("flow:grid").center());
    let doc = &s.app().doc;
    let kids = doc.get(f).unwrap().children.clone();
    // left edge of the second row: before the third cell
    let w = crate::util::world_aabb(doc, kids[2]);
    let at = crate::canvas::reorder::insertion_at(doc, f, kids[0], DV::new(w.x + 2.0, w.y + 10.0)).unwrap();
    assert_eq!(at.index, 1, "without the dragged cell the third one is second");
    let w = crate::util::world_aabb(doc, kids[3]);
    let at = crate::canvas::reorder::insertion_at(doc, f, kids[0], DV::new(w.x + w.w - 1.0, w.y + 10.0)).unwrap();
    assert_eq!(at.index, 3);
}

#[test]
fn the_checker_lists_a_problem_and_fixes_it_in_one_undo_step() {
    let (mut s, f) = frame_with(0);
    let id = {
        let app = &mut s.shell.app;
        let id = app.doc.alloc_id();
        let mut t = TextProps { content: "Pale".into(), ..Default::default() };
        t.style.font_size = 16.0;
        t.style.fills = vec![Paint::solid(Color::rgb(0xBB, 0xBB, 0xBB))];
        let mut n = Node::new(id, NodeKind::Text(t));
        n.name = "Pale".into();
        n.size = DV::new(60.0, 20.0);
        app.doc.insert(f, n).unwrap()
    };
    let ctx = s.ctx.clone();
    run(&mut s.shell.app, &ctx, Action::A11yChecker);
    s.frame(vec![]);
    s.frame(vec![]);
    assert_eq!(s.app().a11y.issues.len(), 1, "{:?}", s.app().a11y.issues);
    s.click(s.rect_of("a11y-row:0").left_center() + Vec2::new(60.0, 0.0));
    assert_eq!(s.app().selection, [id]);
    s.click(s.rect_of("a11y-fix:0").center());
    assert!(s.app().a11y.issues.is_empty(), "{:?}", s.app().a11y.issues);
    s.cmd_key(Key::Z);
    for _ in 0..12 {
        s.frame(vec![]);
    }
    assert_eq!(s.app().a11y.issues.len(), 1, "undo brings the problem back");
    s.click(s.rect_of("a11y-panel").right_top() + Vec2::new(-24.0, 22.0));
    assert!(!s.app().a11y.open);
}

#[test]
fn bulk_rename_numbers_the_selection_in_one_step() {
    let (mut s, f) = frame_with(3);
    let kids = s.app().doc.get(f).unwrap().children.clone();
    s.shell.app.selection = kids.clone();
    s.cmd_key(Key::R);
    s.frame(vec![]);
    s.frame(vec![]);
    s.cmd_key(Key::A);
    s.type_text("Tile $nn");
    s.key(Key::Enter);
    assert!(s.app().ui.bulk_rename.is_none());
    let names = |s: &Sim| kids.iter().map(|k| s.app().doc.get(*k).unwrap().name.clone()).collect::<Vec<_>>();
    // the front-most layer is the first row of the layers panel
    assert_eq!(names(&s), ["Tile 03", "Tile 02", "Tile 01"]);
    s.cmd_key(Key::Z);
    assert_eq!(names(&s), ["Cell 0", "Cell 1", "Cell 2"]);
    // Escape leaves everything alone, and one layer still renames in place
    s.cmd_key(Key::R);
    s.frame(vec![]);
    s.key(Key::Escape);
    assert!(s.app().ui.bulk_rename.is_none());
    assert_eq!(names(&s), ["Cell 0", "Cell 1", "Cell 2"]);
    s.shell.app.selection = vec![kids[0]];
    s.cmd_key(Key::R);
    assert!(s.app().ui.bulk_rename.is_none());
}

#[test]
fn shortcut_only_commands_are_in_the_palette_and_work() {
    let (mut s, f) = frame_with(3);
    for label in ["Tidy up", "Paste to replace", "Paste over selection", "Copy appearance", "Swap fill and stroke", "Outlines", "Accessibility checker"] {
        assert!(palette_entries(s.app(), label).iter().any(|e| e.0 == label), "{label}");
    }
    let kids = s.app().doc.get(f).unwrap().children.clone();
    let ctx = s.ctx.clone();
    s.shell.app.selection = vec![kids[0]];
    run(&mut s.shell.app, &ctx, Action::RemoveFill);
    assert!(s.app().doc.get(kids[0]).unwrap().fills.is_empty());
    run(&mut s.shell.app, &ctx, Action::CopyAppearance);
    s.shell.app.selection = vec![kids[1]];
    run(&mut s.shell.app, &ctx, Action::PasteAppearance);
    assert!(s.app().doc.get(kids[1]).unwrap().fills.is_empty());
    s.shell.app.layers.expanded.insert(f);
    run(&mut s.shell.app, &ctx, Action::CollapseLayers);
    assert!(s.app().layers.expanded.is_empty());
}

#[test]
fn fill_children_stretch_to_their_column() {
    let (mut s, f) = frame_with(2);
    s.click(s.rect_of("flow:grid").center());
    let kids = s.app().doc.get(f).unwrap().children.clone();
    s.shell.app.edit_nodes(&[f], |n| {
        n.size.x = 400.0;
        n.kind.frame_props_mut().unwrap().auto_layout.as_mut().unwrap().primary_sizing = Sizing::Fixed;
    });
    s.shell.app.edit_nodes(&kids, |n| n.layout_child.horizontal = Sizing::Fill);
    let al = s.app().doc.get(f).unwrap().kind.frame_props().unwrap().auto_layout.unwrap();
    let want = (400.0 - al.padding[1] - al.padding[3] - al.item_spacing) / 2.0;
    assert!((s.app().doc.get(kids[1]).unwrap().size.x - want).abs() < 0.01);
}
