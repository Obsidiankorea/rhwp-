//! 글상자 속 표의 캡션을 그린다.
//!
//! 글상자(사각형 글 상자) 문단에 놓인 표는 `layout_embedded_table`만 거치는데, 그 함수에
//! 캡션 처리가 없어 캡션이 화면·SVG·글 추출 어디에도 나오지 않았다(한/글은 그린다).
//! 본문 표(`layout_table`)와 같은 띠 규칙으로 그린다: 위 캡션은 개체 상자 위끝에 놓이고
//! 격자가 캡션 높이 + 간격만큼 내려가며, 아래 캡션은 격자 아래, 왼쪽 캡션은 격자를 캡션 폭 +
//! 간격만큼 밀고, 오른쪽 캡션은 격자 오른쪽에 놓인다. 캡션 글의 주소는 표 칸과 같은 꼴
//! (글상자 경로 + (표 컨트롤, 65534, 캡션 문단))이라 캐럿·누르기가 캡션으로 이어진다.
//!
//! 문서는 제품 편집 경로(표 삽입 → 캡션 켜기 → 캡션 글 넣기 → 글상자 삽입)로 만든 뒤, 표
//! 문단을 글상자 문단으로 옮긴다(안쪽 표의 캡션을 켜는 편집 API가 아직 없다).

#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use rhwp::model::shape::CaptionDirection;
use rhwp::renderer::render_tree::{BoundingBox, RenderNode, RenderNodeType};
use serde_json::Value;

const CAPTION_TEXT: &str = "글상자표캡션";
const CELL_TEXT: &str = "칸글";
const FIELD_NAME: &str = "캡션누름틀";
const FIELD_VALUE: &str = "채운값";
/// 셀 경로 API에서 표 캡션을 가리키는 셀 번호.
const CAPTION_CELL: usize = 65_534;
/// 캡션과 표 사이 간격(HWPUNIT)과 그 px 값(96dpi).
const SPACING_HU: i32 = 300;
const SPACING_PX: f64 = SPACING_HU as f64 * 96.0 / 7200.0;
/// 왼쪽·오른쪽 캡션 폭(HWPUNIT)과 그 px 값.
const SIDE_WIDTH_HU: u32 = 6000;
const SIDE_WIDTH_PX: f64 = SIDE_WIDTH_HU as f64 * 96.0 / 7200.0;

fn direction_code(direction: CaptionDirection) -> u8 {
    match direction {
        CaptionDirection::Left => 0,
        CaptionDirection::Right => 1,
        CaptionDirection::Top => 2,
        CaptionDirection::Bottom => 3,
    }
}

/// 글상자 하나에 2×2 표 하나가 든 문서. `direction`이 있으면 그 방향의 캡션을 단다.
/// 표는 `treat_as_char`에 따라 글자처럼 취급이거나 문단 기준 자리차지다.
fn fixture(direction: Option<CaptionDirection>, treat_as_char: bool) -> DocumentCore {
    fixture_with_field(direction, treat_as_char, None)
}

/// [`fixture`]와 같되, `field_value`가 있으면 캡션 글 뒤에 그 값이 든 누름틀을 둔다.
fn fixture_with_field(
    direction: Option<CaptionDirection>,
    treat_as_char: bool,
    field_value: Option<&str>,
) -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();

    let created: Value =
        serde_json::from_str(&core.create_table_native(0, 0, 0, 2, 2).unwrap()).unwrap();
    let table_para = created["paraIdx"].as_u64().unwrap() as usize;
    let table_ctrl = created["controlIdx"].as_u64().unwrap() as usize;
    core.insert_text_in_cell_native(0, table_para, table_ctrl, 0, 0, 0, CELL_TEXT)
        .unwrap();
    let placement = if treat_as_char {
        r#"{"treatAsChar":true}"#.to_string()
    } else {
        r#"{"treatAsChar":false,"textWrap":"TopAndBottom","vertRelTo":"Para"}"#.to_string()
    };
    core.set_table_properties_native(0, table_para, table_ctrl, &placement)
        .unwrap();
    if let Some(direction) = direction {
        let json = format!(
            r#"{{"hasCaption":true,"captionDirection":{},"captionSpacing":{SPACING_HU},"captionWidth":{SIDE_WIDTH_HU}}}"#,
            direction_code(direction)
        );
        let result = core
            .set_table_properties_native(0, table_para, table_ctrl, &json)
            .unwrap();
        assert!(result.contains(r#""ok":true"#), "{result}");
        // 새 캡션의 자동 번호 문단을 글만 있는 문단으로 바꿔 글이 정확히 `CAPTION_TEXT`가 되게 한다.
        let Control::Table(table) =
            &mut core.document_mut().sections[0].paragraphs[table_para].controls[table_ctrl]
        else {
            panic!("표 컨트롤");
        };
        let caption = table.caption.as_mut().expect("캡션");
        caption.paragraphs = vec![Paragraph::new_empty_like(&caption.paragraphs[0])];
        core.insert_text_in_cell_by_path(
            0,
            table_para,
            &[(table_ctrl, CAPTION_CELL, 0)],
            0,
            CAPTION_TEXT,
        )
        .unwrap();
        if let Some(value) = field_value {
            core.insert_click_here_field_at_by_path(
                0,
                table_para,
                &[(table_ctrl, CAPTION_CELL, 0)],
                CAPTION_TEXT.chars().count(),
                "안내",
                "",
                FIELD_NAME,
                true,
            )
            .unwrap();
            core.set_field_value_by_name(FIELD_NAME, value).unwrap();
        }
    }

    // 표와 왼쪽·오른쪽 캡션이 모두 들어가는 글상자를 마지막 문단에 만든다.
    let table_width = match &core.document().sections[0].paragraphs[table_para].controls[table_ctrl]
    {
        Control::Table(table) => table.common.width,
        _ => panic!("표 컨트롤"),
    };
    let box_para = core.document().sections[0].paragraphs.len() - 1;
    assert_ne!(box_para, table_para, "표 뒤에 빈 문단이 있어야 한다");
    core.create_shape_control_native(
        0,
        box_para,
        0,
        table_width + SIDE_WIDTH_HU + 4000,
        30_000,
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

    // 표 문단을 통째로 글상자의 문단으로 옮긴다. 글상자 줄 세로 위치는 글상자 안쪽 기준이다.
    let mut doc = core.document().clone();
    let mut host = doc.sections[0].paragraphs.remove(table_para);
    let base = host.line_segs.first().map_or(0, |line| line.vertical_pos);
    for line in &mut host.line_segs {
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
    text_box.paragraphs = vec![host];
    core.set_document(doc);
    core.repaginate_if_needed();
    core
}

#[derive(Debug, Clone, Copy)]
struct Frame {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Frame {
    fn of(bbox: &BoundingBox) -> Self {
        Self {
            x: bbox.x,
            y: bbox.y,
            w: bbox.width,
            h: bbox.height,
        }
    }
    fn right(&self) -> f64 {
        self.x + self.w
    }
    fn bottom(&self) -> f64 {
        self.y + self.h
    }
}

/// 한 쪽에서 찾은 글상자·표·캡션 줄.
#[derive(Debug, Default)]
struct Found {
    text_box: Option<Frame>,
    /// 글상자 안 표.
    table: Option<Frame>,
    /// 캡션 줄의 (상자, 글, 글 런들의 셀 경로).
    caption_lines: Vec<(Frame, String, Vec<Vec<(usize, usize, usize)>>)>,
    /// 표 칸 글이 그려졌는지.
    cell_text: bool,
}

fn collect(node: &RenderNode, in_text_box: bool, out: &mut Found) {
    let in_text_box = in_text_box || matches!(node.node_type, RenderNodeType::TextBox);
    match &node.node_type {
        RenderNodeType::TextBox => out.text_box = Some(Frame::of(&node.bbox)),
        RenderNodeType::Table(_) if in_text_box => out.table = Some(Frame::of(&node.bbox)),
        RenderNodeType::TextLine(line) => {
            let runs: Vec<_> = node
                .children
                .iter()
                .filter_map(|child| match &child.node_type {
                    RenderNodeType::TextRun(run) => Some(run),
                    _ => None,
                })
                .collect();
            let text: String = runs.iter().map(|run| run.text.as_str()).collect();
            if text.contains(CELL_TEXT) {
                out.cell_text = true;
            }
            if line.caption_owner.is_some() {
                assert!(in_text_box, "캡션 줄은 글상자 노드 아래에 있어야 한다");
                let paths = runs
                    .iter()
                    .filter_map(|run| run.cell_context.as_ref())
                    .map(|ctx| {
                        ctx.path
                            .iter()
                            .map(|step| (step.control_index, step.cell_index, step.cell_para_index))
                            .collect()
                    })
                    .collect();
                out.caption_lines.push((Frame::of(&node.bbox), text, paths));
            }
        }
        _ => {}
    }
    for child in &node.children {
        collect(child, in_text_box, out);
    }
}

fn find(core: &DocumentCore) -> Found {
    let mut found = Found::default();
    for page in 0..core.page_count() {
        let tree = core.build_page_render_tree(page).expect("render tree");
        collect(&tree.root, false, &mut found);
    }
    found
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 0.11
}

/// 캡션 한 줄의 상자와, 그 캡션이 없는 같은 문서의 표 상자를 함께 준다.
fn captioned(direction: CaptionDirection, treat_as_char: bool) -> (Found, Frame, Frame, Frame) {
    let found = find(&fixture(Some(direction), treat_as_char));
    let plain = find(&fixture(None, treat_as_char));
    assert!(plain.caption_lines.is_empty(), "{plain:?}");
    let plain_table = plain.table.expect("캡션 없는 글상자 표");
    let table = found.table.expect("글상자 표");
    assert!(found.cell_text && plain.cell_text, "표 칸 글");
    assert_eq!(
        found.caption_lines.len(),
        1,
        "{direction:?} tac={treat_as_char}: 캡션 한 줄이 그려져야 한다: {found:?}"
    );
    let (line, text, _) = &found.caption_lines[0];
    assert_eq!(text.trim_end(), CAPTION_TEXT, "{direction:?}");
    // 표 크기는 캡션과 무관하다.
    assert!(
        close(table.w, plain_table.w) && close(table.h, plain_table.h),
        "{direction:?} tac={treat_as_char}: {table:?} vs {plain_table:?}"
    );
    let line = *line;
    (found, line, table, plain_table)
}

#[test]
fn top_caption_sits_above_the_table_inside_the_text_box() {
    for treat_as_char in [true, false] {
        let (found, line, table, plain) = captioned(CaptionDirection::Top, treat_as_char);
        let text_box = found.text_box.expect("글상자");
        let what = format!("tac={treat_as_char} 캡션 {line:?} 표 {table:?} 글상자 {text_box:?}");
        // 캡션은 캡션 없는 표가 놓이던 자리(개체 상자 위끝)에서 시작하고 글상자 안에 있다.
        assert!(line.y >= plain.y - 0.11, "{what} 기준 {plain:?}");
        assert!(line.y >= text_box.y - 0.11, "{what}");
        assert!(line.bottom() <= table.y + 0.11, "{what}");
        assert!(
            line.x >= table.x - 0.11 && line.right() <= table.right() + 0.11,
            "{what}"
        );
        // 격자는 캡션 높이 + 간격만큼 내려간다. 가로 자리는 그대로다.
        let band = table.y - plain.y;
        assert!(
            band >= line.h + SPACING_PX - 0.11 && band <= line.h + SPACING_PX + 6.0,
            "{what}: 격자가 내려간 양 {band:.2} (줄 {:.2} + 간격 {SPACING_PX:.2})",
            line.h
        );
        assert!(close(table.x, plain.x), "{what} 기준 {plain:?}");
    }
}

#[test]
fn bottom_caption_sits_below_the_table() {
    for treat_as_char in [true, false] {
        let (_, line, table, plain) = captioned(CaptionDirection::Bottom, treat_as_char);
        let what = format!("tac={treat_as_char} 캡션 {line:?} 표 {table:?}");
        // 격자는 움직이지 않고 캡션이 격자 아래끝 + 간격에서 시작한다.
        assert!(
            close(table.x, plain.x) && close(table.y, plain.y),
            "{what} 기준 {plain:?}"
        );
        assert!(
            line.y >= table.bottom() + SPACING_PX - 0.11
                && line.y <= table.bottom() + SPACING_PX + 6.0,
            "{what}"
        );
        assert!(
            line.x >= table.x - 0.11 && line.right() <= table.right() + 0.11,
            "{what}"
        );
    }
}

#[test]
fn left_caption_pushes_the_table_right() {
    for treat_as_char in [true, false] {
        let (_, line, table, plain) = captioned(CaptionDirection::Left, treat_as_char);
        let what = format!("tac={treat_as_char} 캡션 {line:?} 표 {table:?}");
        // 격자가 캡션 폭 + 간격만큼 오른쪽으로 가고 캡션은 그 빈자리에 놓인다.
        assert!(
            close(table.x - plain.x, SIDE_WIDTH_PX + SPACING_PX) && close(table.y, plain.y),
            "{what} 기준 {plain:?}"
        );
        assert!(line.x >= plain.x - 0.11, "{what} 기준 {plain:?}");
        assert!(line.right() <= table.x - SPACING_PX + 0.11, "{what}");
        assert!(
            line.y >= table.y - 0.11 && line.bottom() <= table.bottom() + 0.11,
            "{what}"
        );
    }
}

#[test]
fn right_caption_sits_to_the_right_of_the_table() {
    for treat_as_char in [true, false] {
        let (_, line, table, plain) = captioned(CaptionDirection::Right, treat_as_char);
        let what = format!("tac={treat_as_char} 캡션 {line:?} 표 {table:?}");
        assert!(
            close(table.x, plain.x) && close(table.y, plain.y),
            "{what} 기준 {plain:?}"
        );
        assert!(line.x >= table.right() + SPACING_PX - 0.11, "{what}");
        assert!(
            line.right() <= table.right() + SPACING_PX + SIDE_WIDTH_PX + 0.11,
            "{what}"
        );
        assert!(
            line.y >= table.y - 0.11 && line.bottom() <= table.bottom() + 0.11,
            "{what}"
        );
    }
}

/// 캡션 글 런의 셀 경로는 글상자 경로 뒤에 (표 컨트롤, 65534, 캡션 문단)이 붙은 꼴이고,
/// 그 경로로 모델의 캡션 문단을 찾을 수 있다. 캡션을 누르면 같은 경로가 돌아온다.
#[test]
fn caption_runs_carry_the_caption_cell_path() {
    let core = fixture(Some(CaptionDirection::Top), true);
    let found = find(&core);
    let (line, _, paths) = &found.caption_lines[0];
    assert!(!paths.is_empty(), "캡션 글 런에 셀 문맥이 있어야 한다");
    let (box_para, box_ctrl, table_ctrl) = core.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(pi, para)| {
            para.controls
                .iter()
                .enumerate()
                .find_map(|(ci, control)| match control {
                    Control::Shape(shape) => {
                        let host = shape.drawing()?.text_box.as_ref()?.paragraphs.first()?;
                        let table = host
                            .controls
                            .iter()
                            .position(|inner| matches!(inner, Control::Table(_)))?;
                        Some((pi, ci, table))
                    }
                    _ => None,
                })
        })
        .expect("글상자와 그 안의 표");
    let expected = [(box_ctrl, 0, 0), (table_ctrl, CAPTION_CELL, 0)];
    for path in paths {
        assert_eq!(
            path.as_slice(),
            expected,
            "글상자 (컨트롤, 0, 문단 0) 뒤에 표의 캡션 칸"
        );
        let text = core
            .get_text_in_cell_by_path(0, box_para, path, 0, CAPTION_TEXT.chars().count())
            .expect("캡션 경로로 글 읽기");
        assert_eq!(text, CAPTION_TEXT);
    }

    let hit: Value = serde_json::from_str(
        &core
            .hit_test_native(0, line.x + 4.0, line.y + line.h / 2.0)
            .expect("캡션 누르기"),
    )
    .unwrap();
    assert_eq!(hit["parentParaIndex"], box_para as u64, "{hit}");
    let hit_path: Vec<(u64, u64, u64)> = hit["cellPath"]
        .as_array()
        .unwrap_or_else(|| panic!("캡션 누르기 결과에 셀 경로가 없다: {hit}"))
        .iter()
        .map(|step| {
            (
                step["controlIndex"].as_u64().unwrap(),
                step["cellIndex"].as_u64().unwrap(),
                step["cellParaIndex"].as_u64().unwrap(),
            )
        })
        .collect();
    let expected: Vec<(u64, u64, u64)> = expected
        .iter()
        .map(|&(a, b, c)| (a as u64, b as u64, c as u64))
        .collect();
    assert_eq!(hit_path, expected, "{hit}");
    // 캐럿은 그 캡션 줄 안에 선다.
    let caret = &hit["cursorRect"];
    let (caret_x, caret_y) = (caret["x"].as_f64().unwrap(), caret["y"].as_f64().unwrap());
    assert!(
        caret_x >= line.x - 0.6 && caret_x <= line.right() + 0.6,
        "{hit} 줄 {line:?}"
    );
    assert!(
        caret_y >= line.y - 1.0 && caret_y <= line.bottom(),
        "{hit} 줄 {line:?}"
    );
}

/// 캡션은 SVG와 쪽 글 추출에도 나온다.
#[test]
fn caption_text_reaches_svg_and_page_text() {
    for direction in [
        CaptionDirection::Top,
        CaptionDirection::Bottom,
        CaptionDirection::Left,
        CaptionDirection::Right,
    ] {
        let core = fixture(Some(direction), true);
        let text = core.extract_page_text_native(0).unwrap();
        assert!(text.contains(CAPTION_TEXT), "{direction:?}: {text}");
        let svg = core.render_page_svg_native(0).unwrap();
        // SVG는 글자를 하나씩 내보낸다. 캡션에만 있는 글자 '캡'·'션'이 있어야 한다.
        for ch in ['캡', '션'] {
            assert!(
                svg.contains(&format!(">{ch}</text>")),
                "{direction:?}: SVG에 캡션 글자 {ch:?}가 없다"
            );
        }
    }
}

/// 글상자 안 표의 캡션 문단(모델).
fn caption_paragraph(core: &DocumentCore) -> &Paragraph {
    core.document().sections[0]
        .paragraphs
        .iter()
        .flat_map(|para| para.controls.iter())
        .find_map(|control| match control {
            Control::Shape(shape) => shape.drawing()?.text_box.as_ref(),
            _ => None,
        })
        .and_then(|text_box| {
            text_box
                .paragraphs
                .iter()
                .flat_map(|para| para.controls.iter())
                .find_map(|control| match control {
                    Control::Table(table) => table.caption.as_ref(),
                    _ => None,
                })
        })
        .and_then(|caption| caption.paragraphs.first())
        .expect("글상자 안 표의 캡션 문단")
}

/// 저장 줄 없이 저장된 캡션(누름틀에 값을 채워 HWPX로 낸 문서가 이렇다)은 열 때 줄을 다시
/// 짠다. 글상자 안으로 내려가지 않거나 누름틀이 든 캡션을 건너뛰면 캡션 띠가 기본 줄 높이
/// (400 HWPUNIT)로만 잡혀 캡션 글이 표 격자와 겹친다.
#[test]
fn caption_without_stored_lines_is_rebuilt_on_load_and_clears_the_table() {
    for with_field in [false, true] {
        let mut core = fixture_with_field(
            Some(CaptionDirection::Top),
            true,
            with_field.then_some(FIELD_VALUE),
        );
        // 캡션의 저장 줄을 지운 채로 내보낸다.
        let mut doc = core.document().clone();
        for control in doc.sections[0]
            .paragraphs
            .iter_mut()
            .flat_map(|para| para.controls.iter_mut())
        {
            let Control::Shape(shape) = control else {
                continue;
            };
            let text_box = shape.drawing_mut().unwrap().text_box.as_mut().unwrap();
            for inner in text_box
                .paragraphs
                .iter_mut()
                .flat_map(|para| para.controls.iter_mut())
            {
                if let Control::Table(table) = inner {
                    for para in &mut table.caption.as_mut().unwrap().paragraphs {
                        para.line_segs.clear();
                    }
                }
            }
        }
        core.set_document(doc);
        assert!(caption_paragraph(&core).line_segs.is_empty());

        for (format, bytes) in [
            ("hwpx", core.export_hwpx_native().expect("HWPX 저장")),
            ("hwp", core.export_hwp_native().expect("HWP 저장")),
        ] {
            let reloaded = DocumentCore::from_bytes(&bytes).expect("다시 열기");
            let what = format!("{format} 누름틀={with_field}");
            let para = caption_paragraph(&reloaded);
            assert!(
                para.line_segs.iter().any(|line| line.line_height > 0),
                "{what}: 캡션 줄을 다시 짜야 한다: {:?}",
                para.line_segs
            );
            let found = find(&reloaded);
            let table = found.table.expect("글상자 표");
            assert_eq!(found.caption_lines.len(), 1, "{what}: {found:?}");
            let (line, text, _) = &found.caption_lines[0];
            let expected = if with_field {
                format!("{CAPTION_TEXT}{FIELD_VALUE}")
            } else {
                CAPTION_TEXT.to_string()
            };
            assert_eq!(text.trim_end(), expected, "{what}");
            assert!(
                line.bottom() <= table.y + 0.11,
                "{what}: 캡션 줄 {line:?}이 표 {table:?}와 겹친다"
            );
        }
    }
}
