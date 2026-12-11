//! #10192: 표·그림 캡션 안의 누름틀도 필드 목록에 나오고 이름으로 값을 넣을 수 있다.
//!
//! 누름틀 수집이 표 셀과 그리기 개체만 내려가서 캡션 안 누름틀은 `collect_all_fields`에
//! 없었고, `set_field_value_by_name`은 "필드 이름 없음"으로 실패했다. 문서는 제품 편집
//! 경로(표·그림 삽입 → 캡션 켜기 → 캡션 경로에 누름틀 넣기)로 만들고, 값을 채운 뒤
//! HWP·HWPX 각각 저장 → 다시 열기 → 재저장 → 다시 열기에서 값이 남는지 본다.

#![cfg(not(target_arch = "wasm32"))]

use std::path::PathBuf;

use rhwp::document_core::queries::field_query::{FieldInfo, NestedEntry};
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use serde_json::Value;

const TABLE_FIELD: &str = "표캡션값";
const PICTURE_FIELD: &str = "그림캡션값";
const CELL_FIELD: &str = "뒤표칸";
/// 셀 경로 API에서 표 캡션을 가리키는 셀 번호.
const TABLE_CAPTION_CELL: usize = 65_534;

fn control_index(core: &DocumentCore, para: usize, pick: fn(&Control) -> bool) -> usize {
    core.document().sections[0].paragraphs[para]
        .controls
        .iter()
        .position(pick)
        .expect("컨트롤")
}

/// 캡션 첫 문단을 같은 모양의 **글만 있는** 문단으로 바꾸고 `글`을 넣은 뒤 끝 위치를 준다.
///
/// 새로 켠 캡션은 자동 번호(`그림 [번호]`)를 담는데, 누름틀 넣기 API는 자동 번호가 든 문단에
/// 아직 넣지 못한다(원시 슬롯 검사). 이 검사가 다루는 것은 이미 누름틀이 든 캡션을 **읽고
/// 채우는** 경로이므로, 번호 없는 캡션 문단으로 문서를 만든다.
fn plain_caption(
    core: &mut DocumentCore,
    para: usize,
    control: usize,
    path: &[(usize, usize, usize)],
    text: &str,
) -> usize {
    let caption = match &mut core.document_mut().sections[0].paragraphs[para].controls[control] {
        Control::Table(table) => table.caption.as_mut(),
        Control::Picture(picture) => picture.caption.as_mut(),
        _ => None,
    }
    .expect("캡션");
    let plain = Paragraph::new_empty_like(&caption.paragraphs[0]);
    caption.paragraphs = vec![plain];
    core.insert_text_in_cell_by_path(0, para, path, 0, text)
        .expect("캡션 글");
    text.chars().count()
}

fn table_at_end(core: &mut DocumentCore, rows: u16, columns: u16) -> usize {
    let last = core.document().sections[0].paragraphs.len() - 1;
    core.insert_text_native(0, last, 0, "표 앞").unwrap();
    let result: Value =
        serde_json::from_str(&core.create_table_native(0, last, 3, rows, columns).unwrap())
            .unwrap();
    result["paraIdx"].as_u64().unwrap() as usize
}

/// 그림 캡션·표 캡션에 누름틀을 하나씩, 그 뒤 표의 칸에 누름틀을 하나 둔 문서.
fn captioned_fields() -> DocumentCore {
    let png =
        std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/logo/logo-16.png"))
            .expect("tiny png");
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();

    core.insert_picture_native(
        0,
        0,
        0,
        &[],
        &png,
        9600,
        9600,
        16,
        16,
        "png",
        "",
        None,
        None,
    )
    .expect("그림 삽입");
    let picture = control_index(&core, 0, |c| matches!(c, Control::Picture(_)));
    let result = core
        .set_picture_properties_native(0, 0, picture, r#"{"hasCaption":true}"#)
        .expect("그림 캡션 넣기");
    assert!(result.contains(r#""ok":true"#), "{result}");
    let end = plain_caption(&mut core, 0, picture, &[(picture, 0, 0)], "그림 1. ");
    core.insert_click_here_field_at_by_path(
        0,
        0,
        &[(picture, 0, 0)],
        end,
        "그림 설명",
        "",
        PICTURE_FIELD,
        true,
    )
    .expect("그림 캡션 누름틀");

    let table_para = table_at_end(&mut core, 1, 2);
    let table = control_index(&core, table_para, |c| matches!(c, Control::Table(_)));
    let result = core
        .set_table_properties_native(0, table_para, table, r#"{"hasCaption":true}"#)
        .expect("표 캡션 넣기");
    assert!(result.contains(r#""ok":true"#), "{result}");
    let end = plain_caption(
        &mut core,
        table_para,
        table,
        &[(table, TABLE_CAPTION_CELL, 0)],
        "표 1. ",
    );
    core.insert_click_here_field_at_by_path(
        0,
        table_para,
        &[(table, TABLE_CAPTION_CELL, 0)],
        end,
        "표 설명",
        "",
        TABLE_FIELD,
        true,
    )
    .expect("표 캡션 누름틀");

    // 캡션 뒤 리스트 번호가 밀리지 않는지 보려고 다음 표의 칸에도 누름틀을 둔다.
    let next_para = table_at_end(&mut core, 1, 1);
    let next = control_index(&core, next_para, |c| matches!(c, Control::Table(_)));
    core.insert_click_here_field_at_by_path(
        0,
        next_para,
        &[(next, 0, 0)],
        0,
        "칸",
        "",
        CELL_FIELD,
        true,
    )
    .expect("뒤 표 칸 누름틀");
    core
}

fn field<'a>(fields: &'a [FieldInfo], name: &str) -> &'a FieldInfo {
    fields
        .iter()
        .find(|f| f.field.field_name() == Some(name))
        .unwrap_or_else(|| panic!("필드 '{name}' 없음"))
}

fn assert_caption_location(info: &FieldInfo) {
    assert!(
        matches!(
            info.location.nested_path.as_slice(),
            [NestedEntry::Caption { para_index: 0, .. }]
        ),
        "캡션 위치여야 한다: {:?}",
        info.location.nested_path
    );
}

#[test]
fn caption_click_here_fields_are_listed_with_caption_location() {
    let core = captioned_fields();
    let fields = core.collect_all_fields();
    let picture = field(&fields, PICTURE_FIELD);
    let table = field(&fields, TABLE_FIELD);
    assert_caption_location(picture);
    assert_caption_location(table);
    assert_eq!(picture.value, "");
    assert_eq!(table.value, "");

    // 캡션도 리스트 하나를 차지한다: 표 캡션은 그 표의 마지막 칸 바로 다음 번호이고,
    // 뒤 표의 칸은 그 캡션 바로 다음 번호다(캡션을 안 세면 하나씩 밀린다).
    let (_, lists) = core.collect_fields_and_lists();
    let cell = field(&fields, CELL_FIELD);
    let caption_list = lists.iter().find(|l| l.list_id == table.list_id).unwrap();
    assert!(!caption_list.is_cell);
    assert_eq!(caption_list.cell_index, TABLE_CAPTION_CELL);
    let last_cell = lists
        .iter()
        .filter(|l| {
            l.is_cell
                && l.host_para_index == caption_list.host_para_index
                && l.control_index == caption_list.control_index
        })
        .map(|l| l.list_id)
        .max()
        .expect("표 칸 리스트");
    assert_eq!(table.list_id, last_cell + 1);
    assert_eq!(cell.list_id, table.list_id + 1);

    let picture_list = lists.iter().find(|l| l.list_id == picture.list_id).unwrap();
    assert!(!picture_list.is_cell);
    assert_eq!(picture_list.cell_index, 0);
    assert_ne!(picture.list_id, table.list_id);
}

#[test]
fn caption_field_location_json_names_caption() {
    let core = captioned_fields();
    let json: Value = serde_json::from_str(&core.get_field_list_json()).unwrap();
    let entries = json.as_array().expect("필드 목록");
    for name in [PICTURE_FIELD, TABLE_FIELD] {
        let entry = entries
            .iter()
            .find(|e| e["name"] == name)
            .unwrap_or_else(|| panic!("{name} 없음: {json}"));
        assert_eq!(entry["location"]["path"][0]["type"], "caption", "{entry}");
    }
}

fn fill(core: &mut DocumentCore) {
    core.set_field_value_by_name(PICTURE_FIELD, "수달 사진")
        .expect("그림 캡션 값");
    core.set_field_value_by_name(TABLE_FIELD, "피해 현황")
        .expect("표 캡션 값");
    core.set_field_value_by_name(CELL_FIELD, "칸 값")
        .expect("뒤 표 칸 값");
}

fn assert_filled(core: &DocumentCore, label: &str) {
    assert_eq!(
        field(&core.collect_all_fields(), PICTURE_FIELD)
            .value
            .clone(),
        "수달 사진",
        "{label}"
    );
    assert_eq!(
        field(&core.collect_all_fields(), TABLE_FIELD).value.clone(),
        "피해 현황",
        "{label}"
    );
    assert_eq!(
        field(&core.collect_all_fields(), CELL_FIELD).value.clone(),
        "칸 값",
        "{label}"
    );
    let fields = core.collect_all_fields();
    assert_caption_location(field(&fields, PICTURE_FIELD));
    assert_caption_location(field(&fields, TABLE_FIELD));
}

fn reopen(core: &DocumentCore, hwpx: bool) -> DocumentCore {
    let bytes = if hwpx {
        core.export_hwpx_native().expect("HWPX 저장")
    } else {
        core.export_hwp_native().expect("HWP 저장")
    };
    DocumentCore::from_bytes(&bytes).expect("다시 열기")
}

fn assert_fill_survives_save(hwpx: bool) {
    let label = if hwpx { "HWPX" } else { "HWP" };
    // 빈 누름틀을 담은 문서를 먼저 저장·다시 열어, 파일에서 읽은 캡션 필드를 채운다.
    let mut opened = reopen(&captioned_fields(), hwpx);
    let fields = opened.collect_all_fields();
    assert_caption_location(field(&fields, PICTURE_FIELD));
    assert_caption_location(field(&fields, TABLE_FIELD));

    fill(&mut opened);
    assert_filled(&opened, &format!("{label} 메모리"));
    let reopened = reopen(&opened, hwpx);
    assert_filled(&reopened, &format!("{label} 다시 열기"));
    let resaved = reopen(&reopened, hwpx);
    assert_filled(&resaved, &format!("{label} 재저장 뒤 다시 열기"));
}

#[test]
fn caption_field_value_survives_hwp_save_and_reopen() {
    assert_fill_survives_save(false);
}

#[test]
fn caption_field_value_survives_hwpx_save_and_reopen() {
    assert_fill_survives_save(true);
}

#[test]
fn caption_field_fill_reflows_caption_paragraph() {
    let mut core = captioned_fields();
    fill(&mut core);
    let para = core.document().sections[0]
        .paragraphs
        .iter()
        .find_map(|p| {
            p.controls.iter().find_map(|c| match c {
                Control::Table(t) => t.caption.as_ref(),
                _ => None,
            })
        })
        .expect("표 캡션");
    assert!(para.paragraphs[0].text.contains("피해 현황"));
    // 값을 넣은 캡션 문단은 빈 줄 정보로 남지 않고 그 자리에서 다시 짜인다.
    assert!(!para.paragraphs[0].line_segs.is_empty());
}
