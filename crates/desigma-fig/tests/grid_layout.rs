//! Grid auto layout in the REST JSON: read, written back and read again.

use desigma_doc::{AutoLayout, Document, FrameProps, LayoutDirection, Node, NodeKind, Rect, Sizing};
use desigma_fig::{export_rest_json, import_rest_json};

fn layout_of(doc: &Document) -> AutoLayout {
    let n = doc.nodes.values().find(|n| n.name == "Gallery").expect("the frame");
    n.kind.frame_props().unwrap().auto_layout.expect("auto layout")
}

#[test]
fn grid_layout_survives_a_rest_round_trip() {
    let mut doc = Document::new("t");
    let page = doc.add_page("p");
    let id = doc.alloc_id();
    let mut f = Node::frame(id, Rect::new(0.0, 0.0, 300.0, 200.0));
    f.name = "Gallery".into();
    let al = AutoLayout {
        direction: LayoutDirection::Horizontal,
        columns: Some(4),
        item_spacing: 20.0,
        counter_spacing: 16.0,
        padding: [1.0, 2.0, 3.0, 4.0],
        counter_sizing: Sizing::Hug,
        ..Default::default()
    };
    f.kind = NodeKind::Frame(FrameProps { auto_layout: Some(al), ..Default::default() });
    doc.insert(page, f).unwrap();

    let json = export_rest_json(&doc).to_string();
    assert!(json.contains(r#""layoutMode":"GRID""#) && json.contains(r#""gridColumnCount":4"#));
    assert_eq!(layout_of(&import_rest_json(&json).unwrap()), al);
}
