//! 글상자 속 표가 칸 글로 자라면 글상자 안 뒤 문단과 글상자 뒤 본문이 밀린다.
//!
//! 글자처럼 취급 글상자에 글자처럼 취급 표를 문단마다 하나씩 쌓은 서식에서 표 칸의 누름틀을
//! 채우면 표는 내용만큼 자란다. 그런데 글상자 안 문단은 저장 줄 자리(옛 표 높이)에 그대로
//! 놓여 자란 표가 다음 표를 덮었고, 글상자가 놓인 본문 줄도 옛 높이라 글상자가 뒤 본문을
//! 덮었다. 저장한 파일을 다시 열어도 같았다(한컴은 열 때 다시 조판해 바로 보인다).
//!
//! - 쪽을 나눌 때, 저장 높이가 낡은 글상자 속 표를 다시 재어 그 표가 놓인 저장 줄과 같은
//!   글상자의 뒤 문단, 글상자가 놓인 본문 줄과 현재 높이, 뒤 본문 문단을 같은 차이만큼 옮긴다.
//! - 낡았다는 증거는 칸 문단에 있다: 저장 줄이 없거나(HWPX로 낸 문서), rhwp가 다시 짠
//!   줄이거나(이번 세션, HWP로 낸 문서), 저장 줄이 표 높이를 넘는다.
//! - 글상자 속 표의 칸은 저장 줄 없는 문단을 칸 폭으로 다시 나눈 줄로 그린다(행 높이를 잰
//!   줄과 같은 줄).
//!
//! 문서는 제품 편집 경로(표 삽입 → 누름틀 넣기 → 글상자 삽입)로 만들고 표 문단을 글상자
//! 문단으로 옮긴다(글상자 안에 표를 만드는 편집 API가 아직 없다). 한컴이 저장한 표본
//! (`samples/table-in-tbox.hwp`)으로는 저장 조판을 건드리지 않는 것과 실제 저장 줄에서의
//! 밀림을 본다.

#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use rhwp::model::shape::ShapeObject;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
use serde_json::Value;

const FIELD_NAME: &str = "기상전망";
const SECOND_CELL: &str = "둘째표";
const TAIL: &str = "글상자뒤본문";
/// rhwp가 다시 짠 줄에 다는 표지(bit 31). 한컴이 저장한 줄에는 없다.
const IMPLEMENTATION_LINE: u32 = 1 << 31;
/// 좌표 비교 허용 오차(px).
const SLACK: f64 = 1.0;

fn long_value() -> String {
    "가끔 구름많겠으나 서부내륙은 대체로 흐림. 새벽에 빗방울, 오전부터 늦은 오후 사이 가끔 비 또는 눈.\n"
        .repeat(6)
        .trim_end()
        .to_string()
}

fn table_height(para: &Paragraph) -> (u32, i32) {
    para.controls
        .iter()
        .find_map(|control| match control {
            Control::Table(table) => Some((
                table.common.height,
                i32::from(table.outer_margin_top) + i32::from(table.outer_margin_bottom),
            )),
            _ => None,
        })
        .expect("표 문단")
}

/// 글상자 문단(구역 첫 문단)의 글상자 도형.
fn text_box_shape(core: &DocumentCore) -> &ShapeObject {
    core.document().sections[0].paragraphs[0]
        .controls
        .iter()
        .find_map(|control| match control {
            Control::Shape(shape) => Some(shape.as_ref()),
            _ => None,
        })
        .expect("글상자 도형")
}

/// 글상자 속 둘째 표(글상자 문단 1)의 칸 0 첫 문단을 가리키는 경로.
fn second_table_path(core: &DocumentCore) -> [(usize, usize, usize); 2] {
    let shape_ctrl = core.document().sections[0].paragraphs[0]
        .controls
        .iter()
        .position(|control| matches!(control, Control::Shape(_)))
        .expect("글상자 컨트롤");
    let table_ctrl = text_box_paragraphs(core)[1]
        .controls
        .iter()
        .position(|control| matches!(control, Control::Table(_)))
        .expect("둘째 표 컨트롤");
    [(shape_ctrl, 0, 1), (table_ctrl, 0, 0)]
}

fn text_box_paragraphs(core: &DocumentCore) -> &[Paragraph] {
    &text_box_shape(core)
        .drawing()
        .and_then(|drawing| drawing.text_box.as_ref())
        .expect("글상자")
        .paragraphs
}

/// 글자처럼 취급 글상자 하나에 1×1 글자처럼 취급 표 둘을 문단마다 쌓고, 글상자 뒤에 본문
/// 문단 하나를 둔 문서. 첫 표의 칸에는 빈 누름틀이 있다. 저장 줄은 한컴이 저장한 꼴이다:
/// 표 줄 높이 = 표 높이 + 표 바깥 위·아래 여백, 글상자 줄 높이 = 내용 끝 + 글상자 안 여백 +
/// 글상자 바깥 여백. `size_protect`면 글상자를 크기 고정으로 만든다.
fn fixture_with(size_protect: bool) -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();

    let mut table_paras = Vec::new();
    for text in ["", SECOND_CELL] {
        let last = core.document().sections[0].paragraphs.len() - 1;
        let created: Value =
            serde_json::from_str(&core.create_table_native(0, last, 0, 1, 1).unwrap()).unwrap();
        let para = created["paraIdx"].as_u64().unwrap() as usize;
        let ctrl = created["controlIdx"].as_u64().unwrap() as usize;
        core.set_table_properties_native(0, para, ctrl, r#"{"treatAsChar":true}"#)
            .unwrap();
        if text.is_empty() {
            core.insert_click_here_field_at_by_path(
                0,
                para,
                &[(ctrl, 0, 0)],
                0,
                "안내",
                "",
                FIELD_NAME,
                true,
            )
            .unwrap();
        } else {
            core.insert_text_in_cell_native(0, para, ctrl, 0, 0, 0, text)
                .unwrap();
        }
        table_paras.push(para);
    }

    // 마지막 빈 문단을 [글상자 문단][뒤 본문 문단]으로 만든다.
    let last = core.document().sections[0].paragraphs.len() - 1;
    core.insert_text_native(0, last, 0, TAIL).unwrap();
    core.split_paragraph_native(0, last, 0, None).unwrap();

    let section = &core.document().sections[0];
    let heights: Vec<(u32, i32)> = table_paras
        .iter()
        .map(|&para| table_height(&section.paragraphs[para]))
        .collect();
    let content: i32 = heights.iter().map(|(h, margin)| *h as i32 + margin).sum();
    let table_width = section.paragraphs[table_paras[0]]
        .controls
        .iter()
        .find_map(|control| match control {
            Control::Table(table) => Some(table.common.width),
            _ => None,
        })
        .expect("표 컨트롤");
    core.create_shape_control_native(
        0,
        last,
        0,
        table_width + 2000,
        content as u32 + 2000,
        0,
        0,
        true,
        "TopAndBottom",
        "textbox",
        false,
        false,
        &[],
    )
    .unwrap();

    let mut doc = core.document().clone();
    // 뒤에서부터 빼야 앞 번호가 밀리지 않는다.
    let mut hosts: Vec<Paragraph> = table_paras
        .iter()
        .rev()
        .map(|&para| doc.sections[0].paragraphs.remove(para))
        .collect();
    hosts.reverse();
    let mut vpos = 0;
    for (host, (height, margin)) in hosts.iter_mut().zip(&heights) {
        let band = *height as i32 + margin;
        host.line_segs.truncate(1);
        let line = &mut host.line_segs[0];
        line.tag &= !IMPLEMENTATION_LINE;
        line.vertical_pos = vpos;
        line.line_height = band;
        line.text_height = band;
        line.baseline_distance = band * 85 / 100;
        line.line_spacing = 0;
        vpos += band;
        // 칸 글도 한컴이 적은 줄로 둔다. 표 높이가 낡았다는 증거는 편집이 만든다.
        for control in &mut host.controls {
            if let Control::Table(table) = control {
                for line in table
                    .cells
                    .iter_mut()
                    .flat_map(|cell| &mut cell.paragraphs)
                    .flat_map(|para| &mut para.line_segs)
                {
                    line.tag &= !IMPLEMENTATION_LINE;
                }
            }
        }
    }
    let box_para = doc.sections[0]
        .paragraphs
        .iter()
        .position(|para| {
            para.controls
                .iter()
                .any(|control| matches!(control, Control::Shape(_)))
        })
        .expect("글상자 문단");
    // 앞의 표 문단들을 뺐으므로 글상자 문단이 구역의 첫 문단이다.
    assert_eq!(box_para, 0);
    let band = {
        let Some(Control::Shape(shape)) = doc.sections[0].paragraphs[box_para]
            .controls
            .iter_mut()
            .find(|control| matches!(control, Control::Shape(_)))
        else {
            unreachable!()
        };
        let text_box = shape.drawing_mut().unwrap().text_box.as_mut().unwrap();
        text_box.paragraphs = hosts;
        // 한컴은 글상자의 현재 높이를 내용 끝 + 안 여백으로 적는다.
        let frame = vpos + i32::from(text_box.margin_top) + i32::from(text_box.margin_bottom);
        shape.shape_attr_mut().current_height = frame as u32;
        let common = shape.common_mut();
        common.height = frame as u32;
        common.size_protect = size_protect;
        frame + i32::from(common.margin.top) + i32::from(common.margin.bottom)
    };
    let line = doc.sections[0].paragraphs[box_para]
        .line_segs
        .first_mut()
        .expect("글상자 문단의 저장 줄");
    line.tag &= !IMPLEMENTATION_LINE;
    line.line_height = band;
    line.text_height = band;
    line.baseline_distance = band * 85 / 100;
    line.vertical_pos = 0;
    let end = line.vertical_pos + band + line.line_spacing;
    // 뒤 본문 문단은 글상자 줄 끝에 잇는다.
    for para in doc.sections[0].paragraphs.iter_mut().skip(box_para + 1) {
        for (index, line) in para.line_segs.iter_mut().enumerate() {
            line.tag &= !IMPLEMENTATION_LINE;
            if index == 0 {
                line.vertical_pos = end;
            }
        }
    }
    core.set_document(doc);
    core.repaginate_if_needed();
    core
}

fn fixture() -> DocumentCore {
    fixture_with(false)
}

#[derive(Debug, Default)]
struct Found {
    /// 글상자 (위, 아래).
    text_box: Option<(f64, f64)>,
    /// 글상자 문단에 바로 놓인 표들의 (위, 아래), 문서 순서.
    tables: Vec<(f64, f64)>,
    /// 표 칸 글줄들의 (위, 아래)와 그 줄이 든 칸의 (위, 아래).
    cell_lines: Vec<((f64, f64), (f64, f64))>,
    /// 글상자 뒤 본문 줄의 위.
    tail_top: Option<f64>,
}

fn line_text(node: &RenderNode) -> String {
    node.children
        .iter()
        .filter_map(|child| match &child.node_type {
            RenderNodeType::TextRun(run) => Some(run.text.as_str()),
            _ => None,
        })
        .collect()
}

fn collect(
    node: &RenderNode,
    in_text_box: bool,
    parent_text_box: bool,
    cell: Option<(f64, f64)>,
    out: &mut Found,
) {
    let is_text_box = matches!(node.node_type, RenderNodeType::TextBox);
    let span = (node.bbox.y, node.bbox.y + node.bbox.height);
    let mut cell = cell;
    match &node.node_type {
        RenderNodeType::TextBox => out.text_box = Some(span),
        RenderNodeType::Table(_) if parent_text_box => out.tables.push(span),
        RenderNodeType::TableCell(_) if in_text_box => cell = Some(span),
        RenderNodeType::TextLine(_) => {
            let text = line_text(node);
            if !in_text_box && text.contains(TAIL) {
                out.tail_top = Some(node.bbox.y);
            }
            if let Some(cell) = cell.filter(|_| !text.trim().is_empty()) {
                out.cell_lines.push((span, cell));
            }
        }
        _ => {}
    }
    for child in &node.children {
        collect(child, in_text_box || is_text_box, is_text_box, cell, out);
    }
}

fn find(core: &DocumentCore) -> Found {
    let mut found = Found::default();
    for page in 0..core.page_count() {
        let tree = core.build_page_render_tree(page).expect("render tree");
        collect(&tree.root, false, false, None, &mut found);
        if found.text_box.is_some() {
            // 글상자와 뒤 문단은 같은 쪽에 있다(짧은 문서).
            break;
        }
    }
    found
}

/// 칸 글줄은 제 칸 안에 있고 서로 겹치지 않는다(저장 줄 없는 글을 행 높이와 다른 줄 수로
/// 그리면 칸을 넘는다).
fn assert_cell_lines(found: &Found, what: &str) {
    assert!(!found.cell_lines.is_empty(), "{what}");
    for (line, cell) in &found.cell_lines {
        assert!(
            line.0 >= cell.0 - SLACK && line.1 <= cell.1 + SLACK,
            "칸 글줄 {line:?}이 제 칸 {cell:?} 안에 있어야 한다 {what}"
        );
    }
    let mut lines: Vec<(f64, f64)> = found.cell_lines.iter().map(|(line, _)| *line).collect();
    lines.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    for pair in lines.windows(2) {
        assert!(
            pair[1].0 >= pair[0].1 - SLACK,
            "칸 글줄이 겹친다 {pair:?} {what}"
        );
    }
}

/// 겹침이 없는 배치인지 본다: 표는 차례로 쌓이고, 칸 글은 제 칸 안에 있고, 글상자는 표를 다
/// 담고, 뒤 본문은 글상자 아래에 있다. (첫 표의 높이, 글상자 높이)를 돌려준다.
fn assert_flows(found: &Found, what: &str) -> (f64, f64) {
    let what = format!("{what}: {found:?}");
    let (box_top, box_bottom) = found
        .text_box
        .unwrap_or_else(|| panic!("글상자 없음 {what}"));
    assert_eq!(found.tables.len(), 2, "{what}");
    let (first, second) = (found.tables[0], found.tables[1]);
    assert!(first.0 >= box_top - SLACK, "{what}");
    assert!(
        second.0 >= first.1 - SLACK,
        "둘째 표가 첫 표 아래에서 시작해야 한다 {what}"
    );
    assert!(
        box_bottom >= second.1 - SLACK,
        "글상자가 표를 다 담아야 한다 {what}"
    );
    let tail = found
        .tail_top
        .unwrap_or_else(|| panic!("뒤 본문 없음 {what}"));
    assert!(
        tail >= box_bottom - SLACK,
        "뒤 본문이 글상자 아래에 있어야 한다 {what}"
    );
    assert_cell_lines(found, &what);
    (first.1 - first.0, box_bottom - box_top)
}

/// 저장한 바이트를 다시 연 문서들: (형식 이름, 문서).
fn reopened(core: &DocumentCore) -> Vec<(&'static str, DocumentCore)> {
    [
        ("hwpx", core.export_hwpx_native().expect("HWPX 저장")),
        ("hwp", core.export_hwp_native().expect("HWP 저장")),
        (
            "hwp(어댑터)",
            core.export_hwp_with_adapter().expect("HWP 어댑터 저장"),
        ),
    ]
    .into_iter()
    .map(|(format, bytes)| (format, DocumentCore::from_bytes(&bytes).expect("다시 열기")))
    .collect()
}

#[test]
fn stored_layout_is_left_alone() {
    let core = fixture();
    let found = find(&core);
    assert_flows(&found, "채우기 전");
    // 편집하지 않은 표의 저장 줄과 글상자 높이는 쪽을 나눠도 그대로다.
    let shape = text_box_shape(&core);
    assert_eq!(shape.shape_attr().current_height, shape.common().height);
    for para in text_box_paragraphs(&core) {
        let (height, margin) = table_height(para);
        assert_eq!(para.line_segs.len(), 1);
        assert_eq!(para.line_segs[0].text_height, height as i32 + margin);
        assert_eq!(para.line_segs[0].tag & IMPLEMENTATION_LINE, 0);
    }
}

#[test]
fn filling_a_cell_pushes_later_text_box_paragraphs_and_the_body() {
    let mut core = fixture();
    let (table_before, box_before) = assert_flows(&find(&core), "채우기 전");
    core.set_field_value_by_name(FIELD_NAME, &long_value())
        .unwrap();
    core.repaginate_if_needed();
    let (table_after, box_after) = assert_flows(&find(&core), "채운 뒤(메모리)");
    assert!(
        table_after > table_before + 60.0,
        "첫 표가 채운 글만큼 자라야 한다: {table_before:.1} → {table_after:.1}"
    );
    assert!(
        (box_after - box_before - (table_after - table_before)).abs() <= SLACK,
        "글상자는 표가 자란 만큼 자란다: 표 {table_before:.1} → {table_after:.1}, \
         글상자 {box_before:.1} → {box_after:.1}"
    );

    // 모델도 한컴이 저장하는 꼴이다: 표 높이와 표 줄, 글상자 현재 높이와 글상자 줄이 맞는다.
    let shape = text_box_shape(&core);
    let paragraphs = text_box_paragraphs(&core);
    let (height, margin) = table_height(&paragraphs[0]);
    assert_eq!(
        paragraphs[0].line_segs[0].text_height,
        height as i32 + margin
    );
    assert_eq!(
        paragraphs[1].line_segs[0].vertical_pos,
        height as i32 + margin,
        "둘째 표 문단은 자란 첫 표 줄 바로 아래다"
    );
    let common = shape.common();
    assert!(shape.shape_attr().current_height > common.height);
    let host = &core.document().sections[0].paragraphs[0].line_segs[0];
    assert_eq!(
        host.text_height,
        shape.shape_attr().current_height as i32
            + i32::from(common.margin.top)
            + i32::from(common.margin.bottom)
    );
    assert_eq!(host.tag & IMPLEMENTATION_LINE, 0);
}

/// 쪽을 다시 나눈 뒤 저장한 문서와, 다시 나누지 않고 저장해 저장 줄이 옛 자리로 남은 문서
/// 모두 다시 열면 겹치지 않는다.
#[test]
fn reopened_files_flow_without_overlap() {
    for repaginate in [true, false] {
        let mut core = fixture();
        let (before, _) = assert_flows(&find(&core), "채우기 전");
        core.set_field_value_by_name(FIELD_NAME, &long_value())
            .unwrap();
        if repaginate {
            core.repaginate_if_needed();
        }
        for (format, reopened) in reopened(&core) {
            let (after, _) = assert_flows(
                &find(&reopened),
                &format!("{format} 다시 열기(쪽 다시 나눔={repaginate})"),
            );
            assert!(
                after > before + 60.0,
                "{format} 쪽 다시 나눔={repaginate}: 첫 표 {before:.1} → {after:.1}"
            );
        }
    }
}

/// HWPX로 낸 문서는 채운 칸 글의 저장 줄이 없다. 다시 열면 그 글을 칸 폭으로 나눈 줄로
/// 행 높이를 재고, 같은 줄로 그린다. 띄어쓰기 없이 긴 낱말이 이어진 글은 나누지 않은 조판
/// 결과와 줄 수가 달라, 다른 줄로 그리면 글이 칸을 넘는다.
#[test]
fn reopened_hwpx_draws_cell_text_with_the_measured_lines() {
    let word = "경남서부내륙새벽한때비또는눈오전부터늦은오후사이가끔비";
    let value = [word; 8].join(" ");
    let mut core = fixture();
    core.set_field_value_by_name(FIELD_NAME, &value).unwrap();
    let bytes = core.export_hwpx_native().expect("HWPX 저장");
    let reopened = DocumentCore::from_bytes(&bytes).expect("다시 열기");
    let unstored = text_box_paragraphs(&reopened)[0]
        .controls
        .iter()
        .find_map(|control| match control {
            Control::Table(table) => Some(table.cells[0].paragraphs[0].line_segs.is_empty()),
            _ => None,
        })
        .expect("첫 표");
    assert!(unstored, "HWPX로 낸 채운 칸 글에는 저장 줄이 없다");
    let found = find(&reopened);
    assert_flows(&found, "hwpx 다시 열기");
    assert!(found.cell_lines.len() >= 5, "{found:?}");
}

/// 누름틀이 아닌 칸 글 편집(여러 줄이 되는 글을 더한다)도 같다.
#[test]
fn adding_lines_to_a_cell_pushes_the_body() {
    let mut core = fixture();
    let (_, box_before) = assert_flows(&find(&core), "넣기 전");
    // 둘째 표(글상자 문단 1)의 칸 글 뒤에 여러 줄이 되는 글을 더한다.
    let path = second_table_path(&core);
    core.insert_text_in_cell_by_path(
        0,
        0,
        &path,
        SECOND_CELL.chars().count(),
        &long_value().replace('\n', " "),
    )
    .unwrap();
    core.repaginate_if_needed();
    let (_, box_after) = assert_flows(&find(&core), "넣은 뒤(메모리)");
    assert!(
        box_after > box_before + 40.0,
        "글상자가 더한 줄만큼 자라야 한다: {box_before:.1} → {box_after:.1}"
    );
    for (format, reopened) in reopened(&core) {
        assert_flows(&find(&reopened), &format!("{format} 다시 열기"));
    }
}

/// 글상자 속 표에 줄을 넣으면 표 줄은 편집이 옮긴다. 글상자 줄도 그 내용을 담아야 한다.
#[test]
fn inserting_table_rows_pushes_the_body() {
    let mut core = fixture();
    let (_, box_before) = assert_flows(&find(&core), "넣기 전");
    let path = second_table_path(&core);
    for _ in 0..3 {
        core.insert_table_row_by_path_native(0, 0, &path, 0, true)
            .unwrap();
    }
    core.repaginate_if_needed();
    let (_, box_after) = assert_flows(&find(&core), "줄 넣은 뒤(메모리)");
    assert!(
        box_after > box_before + 30.0,
        "글상자가 넣은 줄만큼 자라야 한다: {box_before:.1} → {box_after:.1}"
    );
    for (format, reopened) in reopened(&core) {
        assert_flows(&find(&reopened), &format!("{format} 다시 열기"));
    }
}

/// 자란 표가 다시 줄면 글상자와 뒤 본문도 따라 올라온다(선언 높이보다 줄지는 않는다).
#[test]
fn shrinking_a_cell_pulls_the_body_back() {
    let mut core = fixture();
    let before = find(&core);
    let (table_before, box_before) = assert_flows(&before, "채우기 전");
    core.set_field_value_by_name(FIELD_NAME, &long_value())
        .unwrap();
    core.repaginate_if_needed();
    let grown = find(&core);
    assert_flows(&grown, "채운 뒤");
    core.set_field_value_by_name(FIELD_NAME, "맑음").unwrap();
    core.repaginate_if_needed();
    let after = find(&core);
    let (table_after, box_after) = assert_flows(&after, "짧게 고친 뒤");
    assert!(
        (table_after - table_before).abs() <= SLACK && (box_after - box_before).abs() <= SLACK,
        "표 {table_before:.1} → {table_after:.1}, 글상자 {box_before:.1} → {box_after:.1}"
    );
    assert!(
        (after.tail_top.unwrap() - before.tail_top.unwrap()).abs() <= SLACK,
        "뒤 본문이 제자리로 돌아와야 한다: {:?} → {:?} → {:?}",
        before.tail_top,
        grown.tail_top,
        after.tail_top
    );
}

/// 크기 고정 글상자는 내용에 따라 자라지 않는다. 안쪽 표 줄은 밀리지만 글상자가 놓인 본문
/// 저장 줄과 현재 높이는 그대로다.
#[test]
fn size_protected_text_box_keeps_its_stored_row() {
    let mut core = fixture_with(true);
    let host_before = core.document().sections[0].paragraphs[0].line_segs[0].clone();
    let current_before = text_box_shape(&core).shape_attr().current_height;
    core.set_field_value_by_name(FIELD_NAME, &long_value())
        .unwrap();
    core.repaginate_if_needed();

    let found = find(&core);
    assert_eq!(found.tables.len(), 2, "{found:?}");
    assert!(
        found.tables[1].0 >= found.tables[0].1 - SLACK,
        "둘째 표가 첫 표 아래에서 시작해야 한다 {found:?}"
    );
    assert_cell_lines(&found, "크기 고정");
    let host_after = &core.document().sections[0].paragraphs[0].line_segs[0];
    assert_eq!(host_after.text_height, host_before.text_height);
    assert_eq!(host_after.line_height, host_before.line_height);
    assert_eq!(
        text_box_shape(&core).shape_attr().current_height,
        current_before
    );
}

// ─── 한컴이 저장한 표본 ───────────────────────────────────────────────

const SAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/samples/table-in-tbox.hwp");

/// 표본의 글상자 문단(구역 0 문단 4)과 그 글상자 문단들.
fn sample_text_box(core: &DocumentCore) -> (&ShapeObject, &[Paragraph]) {
    let shape = core.document().sections[0].paragraphs[4]
        .controls
        .iter()
        .find_map(|control| match control {
            Control::Shape(shape) => Some(shape.as_ref()),
            _ => None,
        })
        .expect("표본의 글상자");
    let paragraphs = &shape
        .drawing()
        .and_then(|drawing| drawing.text_box.as_ref())
        .expect("글상자")
        .paragraphs;
    (shape, paragraphs)
}

/// 글상자 문단마다 (저장 줄들의 (vpos, 줄 높이), 글자처럼 취급 표 높이들).
fn stored_rows(paragraphs: &[Paragraph]) -> Vec<(Vec<(i32, i32)>, Vec<u32>)> {
    paragraphs
        .iter()
        .map(|para| {
            (
                para.line_segs
                    .iter()
                    .map(|line| (line.vertical_pos, line.line_height))
                    .collect(),
                para.controls
                    .iter()
                    .filter_map(|control| match control {
                        Control::Table(table) => Some(table.common.height),
                        _ => None,
                    })
                    .collect(),
            )
        })
        .collect()
}

/// 한컴이 저장한 글상자 속 표는 다시 재지 않는다: 열어 쪽을 나눈 뒤에도 저장 줄, 표 높이,
/// 글상자 현재 높이가 파일 그대로다(실측값).
#[test]
fn hancom_stored_text_box_tables_are_not_remeasured() {
    let core = DocumentCore::from_bytes(&std::fs::read(SAMPLE).unwrap()).unwrap();
    let (shape, paragraphs) = sample_text_box(&core);
    assert_eq!(shape.common().height, 63947);
    assert_eq!(shape.shape_attr().current_height, 65166);
    assert_eq!(
        core.document().sections[0].paragraphs[4].line_segs[0].line_height,
        65167
    );
    let rows = stored_rows(paragraphs);
    assert_eq!(rows[0], (vec![(0, 3546)], vec![3266]));
    assert_eq!(rows[1].0, vec![(4146, 1500)]);
    assert_eq!(rows[6], (vec![(17946, 3546)], vec![3266]));
    assert_eq!(rows[11], (vec![(31692, 11063)], vec![10781]));
}

/// 한컴이 저장한 줄 위에서도 같다: 글상자 첫 문단의 표 칸에 글을 더하면 표가 놓인 저장 줄이
/// 표와 같이 자라고, 같은 글상자의 뒤 문단은 그 차이만큼 내려간다. 다시 열어도 같다.
#[test]
fn hancom_stored_rows_move_with_a_grown_table() {
    let mut core = DocumentCore::from_bytes(&std::fs::read(SAMPLE).unwrap()).unwrap();
    let (shape_ctrl, table_ctrl) = {
        let para = &core.document().sections[0].paragraphs[4];
        let shape_ctrl = para
            .controls
            .iter()
            .position(|control| matches!(control, Control::Shape(_)))
            .unwrap();
        let (_, paragraphs) = sample_text_box(&core);
        let table_ctrl = paragraphs[0]
            .controls
            .iter()
            .position(|control| matches!(control, Control::Table(_)))
            .unwrap();
        (shape_ctrl, table_ctrl)
    };
    let before = stored_rows(sample_text_box(&core).1);
    let current_before = sample_text_box(&core).0.shape_attr().current_height;

    let path = [(shape_ctrl, 0, 0), (table_ctrl, 0, 0)];
    core.insert_text_in_cell_by_path(0, 4, &path, 0, &long_value().replace('\n', " "))
        .unwrap();
    core.repaginate_if_needed();

    let check = |core: &DocumentCore, what: &str| {
        let (shape, paragraphs) = sample_text_box(core);
        let after = stored_rows(paragraphs);
        let delta = after[0].1[0] as i32 - before[0].1[0] as i32;
        assert!(delta > 4000, "{what}: 표가 자라야 한다 ({delta})");
        assert_eq!(
            after[0].0[0].1,
            before[0].0[0].1 + delta,
            "{what}: 표 줄이 표와 같이 자란다"
        );
        for (index, (row, old)) in after.iter().zip(&before).enumerate().skip(1) {
            assert_eq!(
                row.1, old.1,
                "{what}: 다른 표 높이는 그대로다 (문단 {index})"
            );
            let moved: Vec<(i32, i32)> = old.0.iter().map(|(v, h)| (v + delta, *h)).collect();
            assert_eq!(
                row.0, moved,
                "{what}: 뒤 문단 {index}은 같은 차이만큼 내려간다"
            );
        }
        // 저장본의 글상자 줄(65167)과 현재 높이(65166)가 1 어긋나 있다.
        let grown = shape.shape_attr().current_height as i32 - current_before as i32;
        assert!(
            (grown - delta).abs() <= 1,
            "{what}: 글상자 현재 높이도 같은 차이만큼 자란다 ({grown} / {delta})"
        );
    };
    check(&core, "메모리");
    for (format, reopened) in reopened(&core) {
        check(&reopened, format);
    }
}
