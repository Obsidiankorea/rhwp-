//! 빈 누름틀 안내문이 든 오른쪽·가운데 정렬 줄은 안내문을 포함해 다시 정렬한다.
//!
//! 안내문(편집 화면에만 보이는 빨간 기울임 글)은 줄을 짠 뒤에 끼워 넣는 마커라 뒤 글을
//! 오른쪽으로 밀기만 했다. 왼쪽 정렬 줄은 그대로 맞지만 오른쪽 정렬 줄은 안내문 폭만큼,
//! 가운데 정렬 줄은 그 절반만큼 줄 상자 밖으로 나갔다 — 오른쪽 정렬 표 캡션
//! `(〈안내문〉, 금일 06:00 기준)`의 뒤 글이 표 오른끝을 넘어 글상자에 잘렸다. 한/글 편집
//! 화면은 안내문을 포함한 줄을 정렬하므로 캡션이 표 폭을 벗어나지 않는다.
//!
//! 본문 표 캡션, 글상자 속 표 캡션, 표 칸의 보통 문단에서 줄의 모든 글 런이 줄 상자(표·칸)
//! 가로 범위 안에 있는지 본다. 인쇄 자리(`print_bbox`)는 안내문 없는 원래 자리다.

#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
use serde_json::Value;

const BEFORE: &str = "(";
const AFTER: &str = ", 금일 06:00 기준)";
const GUIDE: &str = "기준강수량";
const FIELD_NAME: &str = "기준강수량";
/// 셀 경로 API에서 표 캡션을 가리키는 셀 번호.
const CAPTION_CELL: usize = 65_534;
const EPS: f64 = 0.11;

/// 글이 놓이는 자리: 본문 표의 캡션, 글상자 속 표의 캡션, 본문 표 첫 칸의 문단.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Host {
    BodyCaption,
    TextBoxCaption,
    Cell,
}

/// `(〈빈 누름틀: guide〉, 금일 06:00 기준)` 한 줄을 `alignment`로 정렬해 `host`에 둔 문서.
fn fixture(host: Host, alignment: &str, guide: &str) -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    let created: Value =
        serde_json::from_str(&core.create_table_native(0, 0, 0, 1, 2).unwrap()).unwrap();
    let para = created["paraIdx"].as_u64().unwrap() as usize;
    let ctrl = created["controlIdx"].as_u64().unwrap() as usize;

    let cell = if host == Host::Cell {
        0
    } else {
        let result = core
            .set_table_properties_native(
                0,
                para,
                ctrl,
                r#"{"hasCaption":true,"captionDirection":2}"#,
            )
            .unwrap();
        assert!(result.contains(r#""ok":true"#), "{result}");
        // 새 캡션의 자동 번호 문단을 글만 있는 문단으로 바꾼다.
        let Control::Table(table) =
            &mut core.document_mut().sections[0].paragraphs[para].controls[ctrl]
        else {
            panic!("표 컨트롤");
        };
        let caption = table.caption.as_mut().expect("캡션");
        caption.paragraphs = vec![Paragraph::new_empty_like(&caption.paragraphs[0])];
        CAPTION_CELL
    };
    let path = [(ctrl, cell, 0)];
    core.insert_text_in_cell_by_path(0, para, &path, 0, &format!("{BEFORE}{AFTER}"))
        .unwrap();
    core.insert_click_here_field_at_by_path(
        0,
        para,
        &path,
        BEFORE.chars().count(),
        guide,
        "",
        FIELD_NAME,
        true,
    )
    .unwrap();
    core.apply_para_format_in_cell_by_path(
        0,
        para,
        &path,
        &format!(r#"{{"alignment":"{alignment}"}}"#),
    )
    .unwrap();

    if host == Host::TextBoxCaption {
        let table_width = match &core.document().sections[0].paragraphs[para].controls[ctrl] {
            Control::Table(table) => table.common.width,
            _ => panic!("표 컨트롤"),
        };
        let box_para = core.document().sections[0].paragraphs.len() - 1;
        assert_ne!(box_para, para, "표 뒤에 빈 문단이 있어야 한다");
        core.create_shape_control_native(
            0,
            box_para,
            0,
            table_width + 2000,
            20_000,
            0,
            0,
            false,
            "TopAndBottom",
            "textbox",
            false,
            false,
            &[],
        )
        .unwrap();
        // 표 문단을 통째로 글상자의 문단으로 옮긴다(안쪽 표의 캡션을 켜는 편집 API가 없다).
        let mut doc = core.document().clone();
        let mut host_para = doc.sections[0].paragraphs.remove(para);
        let base = host_para
            .line_segs
            .first()
            .map_or(0, |line| line.vertical_pos);
        for line in &mut host_para.line_segs {
            line.vertical_pos -= base;
        }
        let text_box = doc.sections[0]
            .paragraphs
            .iter_mut()
            .flat_map(|para| para.controls.iter_mut())
            .find_map(|control| match control {
                Control::Shape(shape) => shape.drawing_mut()?.text_box.as_mut(),
                _ => None,
            })
            .expect("글상자");
        text_box.paragraphs = vec![host_para];
        core.set_document(doc);
        core.repaginate_if_needed();
    }
    core
}

/// 글 런 하나: (왼끝, 오른끝, 글, 인쇄 자리 왼끝).
type Run = (f64, f64, String, Option<f64>);

#[derive(Debug, Default)]
struct Found {
    /// 줄 상자가 되는 개체(캡션이면 표, 칸 문단이면 첫 칸)의 (왼끝, 오른끝).
    frame: Option<(f64, f64)>,
    /// 대상 줄의 폭 있는 글 런들.
    runs: Vec<Run>,
    /// 대상 줄이 몇 개인지(안내문이 접혀도 줄 노드는 하나다).
    lines: usize,
}

fn collect(node: &RenderNode, host: Host, in_first_cell: bool, out: &mut Found) {
    let in_first_cell = match &node.node_type {
        RenderNodeType::TableCell(cell) => cell.row == 0 && cell.col == 0,
        _ => in_first_cell,
    };
    match &node.node_type {
        RenderNodeType::Table(_) if host != Host::Cell => {
            out.frame = Some((node.bbox.x, node.bbox.x + node.bbox.width));
        }
        RenderNodeType::TableCell(_) if host == Host::Cell && in_first_cell => {
            out.frame = Some((node.bbox.x, node.bbox.x + node.bbox.width));
        }
        RenderNodeType::TextLine(line) => {
            let target = if host == Host::Cell {
                in_first_cell
            } else {
                line.caption_owner.is_some()
            };
            if target {
                out.lines += 1;
                for child in &node.children {
                    if let RenderNodeType::TextRun(run) = &child.node_type {
                        if child.bbox.width > 0.0 && !run.text.is_empty() {
                            out.runs.push((
                                child.bbox.x,
                                child.bbox.x + child.bbox.width,
                                run.text.clone(),
                                child.print_bbox.map(|bbox| bbox.x),
                            ));
                        }
                    }
                }
            }
        }
        _ => {}
    }
    for child in &node.children {
        collect(child, host, in_first_cell, out);
    }
}

fn find(core: &DocumentCore, host: Host) -> Found {
    let mut found = Found::default();
    let tree = core.build_page_render_tree(0).expect("render tree");
    collect(&tree.root, host, false, &mut found);
    found
}

/// 줄의 글 런이 차지한 (왼끝, 오른끝)과 줄 상자 (왼끝, 오른끝). 전제(안내문과 앞뒤 글이 다
/// 그려졌는지)도 확인한다.
fn extents(host: Host, alignment: &str, guide: &str) -> ((f64, f64), (f64, f64), Found) {
    let found = find(&fixture(host, alignment, guide), host);
    let what = format!("{host:?} {alignment}: {found:?}");
    let frame = found
        .frame
        .unwrap_or_else(|| panic!("줄 상자 없음: {what}"));
    assert_eq!(found.lines, 1, "{what}");
    let text: String = found.runs.iter().map(|run| run.2.as_str()).collect();
    assert!(text.contains(BEFORE.trim()), "{what}");
    assert!(text.contains("기준)"), "{what}");
    let first_guide: String = guide.chars().take(2).collect();
    assert!(
        found.runs.iter().any(|run| run.2.starts_with(&first_guide)),
        "안내문이 그려져야 한다: {what}"
    );
    let left = found
        .runs
        .iter()
        .map(|run| run.0)
        .fold(f64::INFINITY, f64::min);
    let right = found
        .runs
        .iter()
        .map(|run| run.1)
        .fold(f64::NEG_INFINITY, f64::max);
    ((left, right), frame, found)
}

#[test]
fn right_aligned_line_with_guide_text_stays_inside_its_box() {
    for host in [Host::BodyCaption, Host::TextBoxCaption, Host::Cell] {
        let ((left, right), (frame_left, frame_right), found) = extents(host, "right", GUIDE);
        let what = format!(
            "{host:?}: 글 {left:.1}..{right:.1} 상자 {frame_left:.1}..{frame_right:.1} {found:?}"
        );
        assert!(left >= frame_left - EPS, "{what}");
        assert!(right <= frame_right + EPS, "{what}");
        // 안내문을 포함한 줄이 오른쪽에 붙는다(칸은 안여백만큼 안쪽이다).
        assert!(frame_right - right < 12.0, "{what}");
        // 안내문 앞 글은 안내문 폭만큼 왼쪽으로 갔고, 인쇄 자리는 원래 자리다.
        let (x, _, _, print_x) = found
            .runs
            .iter()
            .find(|run| run.2.starts_with(BEFORE))
            .unwrap_or_else(|| panic!("앞 글 런 없음: {what}"));
        let print_x = print_x.unwrap_or_else(|| panic!("앞 글의 인쇄 자리 없음: {what}"));
        assert!(print_x > x + 10.0, "{what}");
    }
}

#[test]
fn center_aligned_line_with_guide_text_stays_centered() {
    for host in [Host::BodyCaption, Host::TextBoxCaption, Host::Cell] {
        let ((left, right), (frame_left, frame_right), found) = extents(host, "center", GUIDE);
        let what = format!(
            "{host:?}: 글 {left:.1}..{right:.1} 상자 {frame_left:.1}..{frame_right:.1} {found:?}"
        );
        assert!(
            left >= frame_left - EPS && right <= frame_right + EPS,
            "{what}"
        );
        let (center, frame_center) = ((left + right) / 2.0, (frame_left + frame_right) / 2.0);
        assert!((center - frame_center).abs() < 4.0, "{what}");
    }
}

/// 남은 폭보다 긴 안내문은 줄 상자 안에서 접힌다. 접힌 조각도 뒤 글도 상자를 넘지 않는다.
#[test]
fn long_guide_text_wraps_inside_the_box() {
    let long_guide = "안내문구".repeat(30);
    for host in [Host::BodyCaption, Host::TextBoxCaption] {
        for alignment in ["right", "center"] {
            let ((left, right), (frame_left, frame_right), found) =
                extents(host, alignment, &long_guide);
            let what = format!(
                "{host:?} {alignment}: 글 {left:.1}..{right:.1} 상자 {frame_left:.1}..{frame_right:.1}"
            );
            assert!(
                left >= frame_left - EPS && right <= frame_right + EPS,
                "{what}"
            );
            let pieces = found
                .runs
                .iter()
                .filter(|run| run.2.starts_with("안내") || run.2.starts_with("문구"))
                .count();
            assert!(pieces >= 2, "안내문이 접혀야 한다: {what} {found:?}");
        }
    }
}

/// 왼쪽 정렬 줄은 종전 그대로다: 앞 글은 제자리, 안내문이 뒤 글을 오른쪽으로 민다.
#[test]
fn left_aligned_line_keeps_its_origin() {
    for host in [Host::BodyCaption, Host::TextBoxCaption, Host::Cell] {
        let ((left, _), (frame_left, _), found) = extents(host, "left", GUIDE);
        let what = format!("{host:?}: {found:?}");
        assert!(
            left >= frame_left - EPS && left - frame_left < 12.0,
            "{what}"
        );
        let (_, _, _, print_x) = found
            .runs
            .iter()
            .find(|run| run.2.starts_with(BEFORE))
            .unwrap_or_else(|| panic!("앞 글 런 없음: {what}"));
        assert!(print_x.is_none(), "앞 글은 옮기지 않는다: {what}");
    }
}
