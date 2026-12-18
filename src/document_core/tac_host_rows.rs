//! 편집으로 높이가 바뀐 글자처럼 취급 표의 크기와 그 표가 놓인 본문 저장 줄을 맞춘다.
//!
//! 한컴은 칸 높이(cellSz)는 그대로 두고 표 높이(sz)를 행 내용으로 다시 정한다. 표가 놓인
//! 저장 줄도 같은 차이만큼 키우거나 줄이고, 그 뒤 줄과 뒤 문단의 vpos를 같은 차이만큼
//! 옮긴다. 표 앞 줄(구역·단 정의만 든 줄 등)과 문단 사이 간격은 저장값 그대로 둔다.
//! 저장 줄이 옛 높이로 남으면 그 줄을 쓰는 배치가 표를 거절하고, 다시 열면 뒤 문단이
//! 옛 줄 끝으로 올라붙는다. 높이는 쪽 나누기가 잰 값을 쓰고, 줄을 고치면 쪽을 다시 나눈다.
//!
//! 글상자 속 표는 쪽 나누기가 재지 않는다. 글상자 안 문단은 저장 줄 자리에 그대로 놓이고
//! 글자처럼 취급 글상자는 저장 줄 높이로 본문에 놓이므로, 칸 글을 다시 짠 글상자 속 표는
//! 쪽을 나누기 전에 따로 재어 같은 규칙으로 맞춘다([`DocumentCore::sync_textbox_tac_rows`]).
use crate::document_core::DocumentCore;
use crate::model::control::Control;
use crate::model::document::Document;
use crate::model::paragraph::{LineSeg, Paragraph};
use crate::model::shape::{CaptionDirection, ShapeObject, TextWrap, VertRelTo};
use crate::model::table::Table;
use crate::renderer::composer::paragraph_flow_end;
use crate::renderer::layout::control_line_seg_index;
use crate::renderer::pagination::{PageContent, PageItem};
use crate::renderer::px_to_hwpunit;

/// px 왕복 반올림 오차는 높이 변화로 보지 않는다.
const ROUNDING_HU: i64 = 10;

/// 직전 쪽 나누기 측정과 비교할 표: (구역, 문단, 컨트롤, 직전 측정 높이 px).
pub(crate) type TacHostRowCandidate = (usize, usize, usize, f64);

impl DocumentCore {
    /// 이번 쪽 나누기에서 다시 잴, 바뀐 문단의 글자처럼 취급 표와 직전 측정 높이.
    /// 구역 전체를 다시 재는 경우(불러오기 등)는 편집한 표를 가릴 수 없어 넣지 않는다.
    pub(crate) fn tac_host_row_candidates(&self) -> Vec<TacHostRowCandidate> {
        let mut candidates = Vec::new();
        for (section_idx, dirty) in self.dirty_paragraphs.iter().enumerate() {
            let (Some(dirty), Some(section), Some(measured)) = (
                dirty.as_deref(),
                self.document.sections.get(section_idx),
                self.measured_sections.get(section_idx),
            ) else {
                continue;
            };
            for (para_idx, para) in section.paragraphs.iter().enumerate() {
                if !dirty.get(para_idx).copied().unwrap_or(false) {
                    continue;
                }
                for (control_idx, control) in para.controls.iter().enumerate() {
                    if !matches!(control, Control::Table(table) if table.common.treat_as_char) {
                        continue;
                    }
                    if let Some(previous) = measured.get_measured_table(para_idx, control_idx) {
                        candidates.push((
                            section_idx,
                            para_idx,
                            control_idx,
                            previous.total_height,
                        ));
                    }
                }
            }
        }
        candidates
    }

    /// 쪽 나누기가 방금 잰 높이가 직전과 달라진 표의 저장 줄을 맞춘다. 바꾼 것이 있으면 true다.
    /// 쪽 나누기와 같은 측정값을 쓰므로, 다시 쪽을 나누면 저장 줄 경로가 표를 받아들인다.
    pub(crate) fn sync_tac_host_rows(&mut self, candidates: &[TacHostRowCandidate]) -> bool {
        let rounding = crate::renderer::hwpunit_to_px(ROUNDING_HU as i32, self.dpi);
        let mut changed = false;
        for &(section_idx, para_idx, control_idx, previous) in candidates {
            let Some(current) = self
                .measured_sections
                .get(section_idx)
                .and_then(|section| section.get_measured_table(para_idx, control_idx))
                .map(|table| table.total_height)
            else {
                continue;
            };
            if (current - previous).abs() <= rounding {
                continue;
            }
            changed |= self.sync_tac_host_row(section_idx, para_idx, control_idx, current);
        }
        changed
    }

    /// 표 줄을 맞추며 옮긴 문단이 지금 쪽 나누기에서 한 단짜리 쪽 맨 앞에 놓였는데 저장 줄은
    /// 앞 쪽에 이어 있는 자리: (구역, 문단).
    pub(crate) fn shifted_page_starts(&self) -> Vec<(usize, usize)> {
        let mut starts = Vec::new();
        for (section_idx, result) in self.pagination.iter().enumerate() {
            let Some(section) = self.document.sections.get(section_idx) else {
                continue;
            };
            for para_idx in result.pages.iter().skip(1).filter_map(page_start_paragraph) {
                if section
                    .paragraphs
                    .get(para_idx)
                    .is_some_and(|para| para.stored_flow_shifted)
                    && continues_previous(&section.paragraphs, para_idx).is_some()
                {
                    starts.push((section_idx, para_idx));
                }
            }
        }
        starts
    }

    /// 저장 사본에서 그 문단부터 쪽 원점 좌표로 적는다. 한컴은 쪽 첫 문단의 첫 줄 vpos를 그
    /// 문단 위 간격으로 적는다. 앞 쪽에 잇는 저장 줄이 남으면 다시 열 때 저장 사다리를 따르는
    /// 조판이 그 문단을 앞 쪽에 둔다. 편집 중인 저장 줄은 이어 둔 채라 다음 편집도 쪽을 새로
    /// 나눈다(쪽 원점을 편집 중에 적으면 표가 더 자랄 때 그 자리가 강제 쪽 나눔으로 남는다).
    pub(crate) fn write_page_starts(&self, document: &mut Document, starts: &[(usize, usize)]) {
        for &(section_idx, para_idx) in starts {
            let Some(paragraphs) = document
                .sections
                .get_mut(section_idx)
                .map(|section| &mut section.paragraphs)
            else {
                continue;
            };
            let Some((first, previous_end)) = continues_previous(paragraphs, para_idx) else {
                continue;
            };
            let spacing_before = self
                .styles
                .para_styles
                .get(paragraphs[para_idx].para_shape_id as usize)
                .map_or(0, |style| {
                    px_to_hwpunit(style.spacing_before, self.dpi).max(0)
                });
            shift_following(
                paragraphs,
                para_idx,
                Some(previous_end),
                spacing_before.saturating_sub(first),
            );
        }
    }

    /// 바뀐 구역의 글상자 속 글자처럼 취급 표를 [`Self::sync_textbox_tac_rows_in`]으로 맞춘다.
    /// 쪽을 나누기 전에 부른다. 바꾼 것이 있으면 true다.
    pub(crate) fn sync_textbox_tac_rows(&mut self) -> bool {
        let mut changed = false;
        for section_idx in 0..self.document.sections.len() {
            if self
                .dirty_sections
                .get(section_idx)
                .copied()
                .unwrap_or(true)
            {
                changed |= self.sync_textbox_tac_rows_in(section_idx);
            }
        }
        changed
    }

    /// 한 구역의 본문 글상자마다, 저장 높이가 지금 칸 글의 높이가 아닌 글자처럼 취급 표를 다시
    /// 재어 그 표가 놓인 글상자 문단의 저장 줄과 같은 글상자 뒤 문단 vpos를 같은 차이만큼
    /// 옮긴다. 그 결과 글상자 내용이 글상자 줄을 넘거나 줄었으면 글자처럼 취급 글상자가 놓인
    /// 본문 저장 줄과 현재 높이, 뒤 본문 문단 vpos도 맞춘다. 바꾼 것이 있으면 true다.
    ///
    /// 누름틀 채우기처럼 칸 글만 다시 짜는 편집은 표 높이도, 표가 놓인 줄도 건드리지 않는다.
    /// 글상자 안 문단은 저장 줄 자리(옛 표 높이)에 놓이므로 자란 표가 다음 문단을 덮고, 글상자는
    /// 옛 줄 높이로 놓여 뒤 본문을 덮는다. 그대로 저장한 파일을 다시 열어도 같다. 한컴은 열 때
    /// 다시 조판하므로 그런 파일도 바로 보인다.
    ///
    /// 한컴이 저장한 그대로인 표는 건드리지 않는다. rhwp 측정은 한컴 조판값과 조금 다를 수
    /// 있어, 저장 높이가 낡았다는 증거([`table_frame_is_stale`])가 있는 표만 다시 잰다.
    /// 세로쓰기 글상자(줄이 가로로 쌓인다)와 묶음 안 글상자, 표 칸 안 글상자는 다루지 않는다.
    pub(crate) fn sync_textbox_tac_rows_in(&mut self, section_idx: usize) -> bool {
        let Some(section) = self.document.sections.get(section_idx) else {
            return false;
        };
        let measurer = self.table_content_measurer();
        let mut plans = Vec::new();
        for (para_idx, para) in section.paragraphs.iter().enumerate() {
            for (control_idx, control) in para.controls.iter().enumerate() {
                let Control::Shape(shape) = control else {
                    continue;
                };
                let Some(text_box) = shape
                    .drawing()
                    .and_then(|drawing| drawing.text_box.as_ref())
                    .filter(|text_box| text_box.list_attr & 0x07 == 0)
                else {
                    continue;
                };
                let mut stale = false;
                let mut tables = Vec::new();
                for (inner_idx, inner) in text_box.paragraphs.iter().enumerate() {
                    for (table_idx, inner_control) in inner.controls.iter().enumerate() {
                        let Control::Table(table) = inner_control else {
                            continue;
                        };
                        if !table.common.treat_as_char || table.common.height == 0 {
                            continue;
                        }
                        if !table_frame_is_stale(table, 0) {
                            continue;
                        }
                        stale = true;
                        let declared = i64::from(table.common.height);
                        let content = self.table_content_height(&measurer, table);
                        if (content - declared).abs() > ROUNDING_HU {
                            tables.push((inner_idx, table_idx, declared, content));
                        }
                    }
                }
                if stale {
                    plans.push((para_idx, control_idx, tables));
                }
            }
        }

        let mut changed = false;
        for (para_idx, control_idx, tables) in plans {
            let paragraphs = &mut self.document.sections[section_idx].paragraphs;
            let Some(Control::Shape(shape)) = paragraphs[para_idx].controls.get_mut(control_idx)
            else {
                continue;
            };
            let Some(text_box) = shape
                .drawing_mut()
                .and_then(|drawing| drawing.text_box.as_mut())
            else {
                continue;
            };
            let end_before = stored_content_end(&text_box.paragraphs);
            let mut moved = false;
            for (inner_idx, table_idx, declared, content) in tables {
                moved |= move_host_row_with_caption(
                    &mut text_box.paragraphs,
                    inner_idx,
                    table_idx,
                    declared,
                    content,
                    true,
                )
                .is_some();
            }
            let end_after = stored_content_end(&text_box.paragraphs);
            let shifted = match (end_before, end_after) {
                (Some(before), Some(after)) => {
                    fit_textbox_host_row(paragraphs, para_idx, control_idx, before, after, moved)
                }
                _ => None,
            };
            if !moved && shifted.is_none() {
                continue;
            }
            changed = true;
            self.textbox_rows_changed(section_idx, para_idx, shifted.unwrap_or_default());
        }
        changed
    }

    /// 글상자 속 표의 줄·칸 구조를 고친 뒤 부른다. 그 편집은 표 높이와 표가 놓인 글상자
    /// 문단의 저장 줄을 이미 옮겼으므로([`move_host_row`]), 늘어난 내용을 글상자가 담도록
    /// 글자처럼 취급 글상자가 놓인 본문 저장 줄과 현재 높이, 뒤 본문 문단 vpos를 맞춘다.
    /// 편집 전 내용 끝을 모르므로 키우기만 한다. 바꾼 것이 있으면 true다.
    pub(crate) fn grow_textbox_host_row(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        control_idx: usize,
    ) -> bool {
        let Some(paragraphs) = self
            .document
            .sections
            .get_mut(section_idx)
            .map(|section| &mut section.paragraphs)
        else {
            return false;
        };
        let Some(end) = paragraphs
            .get(para_idx)
            .and_then(|para| para.controls.get(control_idx))
            .and_then(|control| match control {
                Control::Shape(shape) => shape.drawing(),
                _ => None,
            })
            .and_then(|drawing| drawing.text_box.as_ref())
            .filter(|text_box| text_box.list_attr & 0x07 == 0)
            .and_then(|text_box| stored_content_end(&text_box.paragraphs))
        else {
            return false;
        };
        let Some(shifted) =
            fit_textbox_host_row(paragraphs, para_idx, control_idx, end, end, false)
        else {
            return false;
        };
        self.textbox_rows_changed(section_idx, para_idx, shifted);
        true
    }

    /// 글상자 문단의 저장 줄을 고친 뒤 그 문단과 옮긴 뒤 문단들을 다시 재게 한다.
    fn textbox_rows_changed(&mut self, section_idx: usize, para_idx: usize, shifted: Vec<usize>) {
        if self
            .composed
            .get(section_idx)
            .is_some_and(|composed| para_idx < composed.len())
        {
            self.recompose_paragraph(section_idx, para_idx);
        }
        self.mark_paragraph_dirty(section_idx, para_idx);
        for index in shifted {
            self.mark_paragraph_dirty(section_idx, index);
        }
        self.mark_section_dirty(section_idx);
    }

    fn sync_tac_host_row(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        control_idx: usize,
        measured_px: f64,
    ) -> bool {
        let content = i64::from(px_to_hwpunit(measured_px, self.dpi));
        let Some(paragraphs) = self
            .document
            .sections
            .get_mut(section_idx)
            .map(|section| &mut section.paragraphs)
        else {
            return false;
        };
        let Some(declared) = paragraphs
            .get(para_idx)
            .and_then(|para| para.controls.get(control_idx))
            .and_then(|ctrl| match ctrl {
                Control::Table(table) => Some(i64::from(table.common.height)),
                _ => None,
            })
        else {
            return false;
        };
        let Some(shifted) = move_host_row(paragraphs, para_idx, control_idx, declared, content)
        else {
            return false;
        };
        self.recompose_paragraph(section_idx, para_idx);
        self.mark_paragraph_dirty(section_idx, para_idx);
        for index in shifted {
            self.mark_paragraph_dirty(section_idx, index);
        }
        self.mark_section_dirty(section_idx);
        true
    }
}

/// 한 문단 목록(본문·셀·글상자) 안에서 `paragraphs[para_idx]`의 글자처럼 취급 표가
/// `declared`에서 `content`로 높이가 바뀌었을 때, 표가 놓인 저장 줄과 같은 저장 흐름의
/// 뒤 문단 vpos를 같은 차이만큼 옮기고 표 높이를 갱신한다.
/// 바뀐 뒤 문단 번호 목록을 돌려주며, 아무것도 바꾸지 않으면 None이다.
pub(crate) fn move_host_row(
    paragraphs: &mut [Paragraph],
    para_idx: usize,
    control_idx: usize,
    declared: i64,
    content: i64,
) -> Option<Vec<usize>> {
    move_host_row_with_caption(paragraphs, para_idx, control_idx, declared, content, false)
}

/// [`move_host_row`]와 같되, `caption_band`가 참이면 위·아래 캡션을 가진 표도 받는다. 그 표의
/// 저장 줄은 표 외곽 상자에 캡션 띠(캡션 높이 + 간격)를 더한 높이다(실측: 표 5128 + 바깥 여백
/// 282 + 캡션 1100 + 간격 283 = 줄 6793). 띠는 그대로 두고 표 높이 차이만큼만 옮긴다.
fn move_host_row_with_caption(
    paragraphs: &mut [Paragraph],
    para_idx: usize,
    control_idx: usize,
    declared: i64,
    content: i64,
    caption_band: bool,
) -> Option<Vec<usize>> {
    let para = paragraphs.get(para_idx)?;
    let Some(Control::Table(table)) = para.controls.get(control_idx) else {
        return None;
    };
    let stacked_caption = table.caption.as_ref().is_some_and(|caption| {
        matches!(
            caption.direction,
            CaptionDirection::Top | CaptionDirection::Bottom
        )
    });
    if !table.common.treat_as_char
        || (table.caption.is_some() && !(caption_band && stacked_caption))
        || table.common.height == 0
        || declared <= 0
    {
        return None;
    }
    // 표 외곽 상자 전체가 그 줄의 글자 높이일 때만 표가 그 저장 줄을 소유한다.
    let row = control_line_seg_index(para, control_idx)?;
    let seg = para.line_segs.get(row)?;
    let frame = declared + i64::from(table.outer_margin_top) + i64::from(table.outer_margin_bottom);
    let old_band = if table.caption.is_some() {
        i64::from(seg.text_height).max(frame)
    } else {
        frame
    };
    if seg.tag & LineSeg::TAG_IMPLEMENTATION_PROPERTY != 0 || i64::from(seg.text_height) != old_band
    {
        return None;
    }
    let delta = content - declared;
    if delta.abs() <= ROUNDING_HU || content <= 0 {
        return None;
    }
    let (Ok(content), Ok(delta), Ok(old_band)) = (
        u32::try_from(content),
        i32::try_from(delta),
        i32::try_from(old_band),
    ) else {
        return None;
    };
    let new_band = old_band.saturating_add(delta);
    let old_end = paragraph_flow_end(para);

    let para = &mut paragraphs[para_idx];
    if let Some(Control::Table(table)) = para.controls.get_mut(control_idx) {
        table.sync_ctrl_height(content);
    }
    for (index, seg) in para.line_segs.iter_mut().enumerate() {
        // 한컴은 문단의 모든 줄 line_height에 가장 높은 줄 높이를 적는다.
        if seg.line_height == old_band {
            seg.line_height = new_band;
        }
        if index == row {
            seg.text_height = new_band;
            seg.baseline_distance = ((i64::from(seg.baseline_distance) * i64::from(new_band)
                + i64::from(old_band) / 2)
                / i64::from(old_band)) as i32;
        } else if index > row {
            seg.vertical_pos = seg.vertical_pos.saturating_add(delta);
        }
    }
    shift_source_positions(para, row + 1, delta);
    Some(shift_following(paragraphs, para_idx + 1, old_end, delta))
}

/// 중첩 표를 따라 내려가는 깊이 한계.
const MAX_NESTED_TABLE_DEPTH: usize = 32;

/// 표의 저장 높이(sz)가 지금 칸 글의 높이가 아니라는 증거가 있는가. 한컴이 저장한 그대로인
/// 표는 칸 문단마다 한컴이 적은 줄이 있고 그 줄이 표 높이 안에 든다. 다음 가운데 하나면
/// 표 높이를 적은 뒤에 칸 글이 바뀐 것이다(안쪽 표도 본다).
///
/// - 저장 줄이 없는 칸 문단: rhwp는 다시 짠 문단을 HWPX로 낼 때 줄을 적지 않는다.
/// - rhwp가 다시 짠 줄(bit 31)을 지닌 칸 문단: 이번 세션의 편집, 또는 HWP로 낸 문서.
/// - 행마다 칸 저장 줄의 가장 아래 끝을 더한 값이 표 높이를 넘는다: 줄은 새로 적혔는데
///   (글자 모양을 입힌 조각 글 등은 bit 31 없이 줄을 적는다) 표 높이는 옛 값이다.
fn table_frame_is_stale(table: &Table, depth: usize) -> bool {
    let relaid = table.cells.iter().any(|cell| {
        cell.paragraphs.iter().any(|para| {
            para.line_segs.is_empty()
                || para
                    .line_segs
                    .iter()
                    .any(|line| line.tag & LineSeg::TAG_IMPLEMENTATION_PROPERTY != 0)
                || (depth < MAX_NESTED_TABLE_DEPTH
                    && para.controls.iter().any(|control| {
                        matches!(control, Control::Table(inner) if table_frame_is_stale(inner, depth + 1))
                    }))
        })
    });
    relaid || stored_rows_outgrow_table(table)
}

/// 행마다 그 행에만 걸친 가로쓰기 칸들의 저장 줄 아래 끝(vpos + 줄 높이) 가운데 가장 큰 값을
/// 더하면 표 높이를 넘는가. 칸 안 여백과 칸 사이 간격은 더하지 않은 하한이다.
fn stored_rows_outgrow_table(table: &Table) -> bool {
    let mut rows = vec![0i64; usize::from(table.row_count)];
    for cell in &table.cells {
        if cell.row_span != 1 || cell.text_direction != 0 {
            continue;
        }
        let Some(row) = rows.get_mut(usize::from(cell.row)) else {
            continue;
        };
        let bottom = cell
            .paragraphs
            .iter()
            .flat_map(|para| &para.line_segs)
            .map(|line| i64::from(line.vertical_pos) + i64::from(line.line_height))
            .max()
            .unwrap_or(0);
        *row = (*row).max(bottom);
    }
    rows.iter().sum::<i64>() > i64::from(table.common.height) + ROUNDING_HU
}

/// 글상자 문단들의 저장 줄이 닿는 가장 아래 끝(마지막 줄 vpos + 줄 높이). 저장 줄이 없거나
/// rhwp가 지어낸 줄(bit 31)뿐인 문단이 있으면 저장 흐름을 알 수 없으므로 None이다.
fn stored_content_end(paragraphs: &[Paragraph]) -> Option<i64> {
    let mut end = None;
    for para in paragraphs {
        let last = para.line_segs.last()?;
        if para
            .line_segs
            .iter()
            .all(|line| line.tag & LineSeg::TAG_IMPLEMENTATION_PROPERTY != 0)
        {
            return None;
        }
        let bottom = i64::from(last.vertical_pos) + i64::from(last.line_height);
        end = Some(end.map_or(bottom, |current: i64| current.max(bottom)));
    }
    end
}

/// 글자처럼 취급 글상자의 내용 끝이 `end_before`에서 `end_after`(글상자 글 영역 기준
/// HWPUNIT)로 바뀌었을 때, 글상자가 놓인 본문 저장 줄과 글상자의 현재 높이를 새 내용에
/// 맞추고 그 뒤 줄과 같은 저장 흐름의 뒤 문단 vpos를 같은 차이만큼 옮긴다. 옮긴 뒤 문단 번호
/// 목록을 돌려주며, 바꾸지 않으면 None이다.
///
/// 한컴은 내용이 넘친 글상자의 선언 높이(sz)는 두고 현재 높이(curSz)와 놓인 줄을 내용 끝 +
/// 글상자 위·아래 안 여백으로 적는다(실측: 선언 30227, 현재 높이·줄 36141 = 내용 끝 35575 +
/// 안 여백 566). 내용이 선언 높이 안에 들면 선언 높이가 그대로 줄 높이다.
///
/// - 내용이 줄을 넘으면 키운다.
/// - 줄이는 것은 이번에 표 줄을 옮겼고(`moved`) 옮기기 전 줄이 그 규칙과 맞았을 때만 한다.
///   저장 줄이 다른 이유로 더 높은 글상자를 내용만 보고 줄이지 않는다.
/// - 크기 고정 글상자는 내용에 따라 자라지 않으므로 두고, 회전·기울임이 있는 글상자는 줄
///   높이가 변환된 외곽 상자라 다루지 않는다.
fn fit_textbox_host_row(
    paragraphs: &mut [Paragraph],
    para_idx: usize,
    control_idx: usize,
    end_before: i64,
    end_after: i64,
    moved: bool,
) -> Option<Vec<usize>> {
    let para = paragraphs.get(para_idx)?;
    let Some(Control::Shape(shape)) = para.controls.get(control_idx) else {
        return None;
    };
    let common = shape.common();
    let attr = shape.shape_attr();
    let text_box = shape.drawing()?.text_box.as_ref()?;
    if !common.treat_as_char
        || common.size_protect
        || common.height == 0
        || attr.group_level != 0
        || attr.rotation_angle != 0
        || attr.render_b.abs() > 1e-6
        || attr.render_c.abs() > 1e-6
    {
        return None;
    }
    let row = control_line_seg_index(para, control_idx)?;
    let seg = para.line_segs.get(row)?;
    let outer = i64::from(common.margin.top) + i64::from(common.margin.bottom);
    let old_band = i64::from(seg.text_height);
    // 글상자 전체가 그 줄의 글자 높이일 때만 글상자가 그 저장 줄을 소유한다(한컴 저장본에서
    // 줄 높이와 현재 높이가 1 어긋나는 것까지 같은 값으로 본다).
    if seg.tag & LineSeg::TAG_IMPLEMENTATION_PROPERTY != 0
        || old_band <= 0
        || (old_band - (i64::from(shape.flow_height_hu()) + outer)).abs() > ROUNDING_HU
    {
        return None;
    }
    let padding = i64::from(text_box.margin_top) + i64::from(text_box.margin_bottom);
    let floor = i64::from(common.height) + outer;
    let band_for = |end: i64| (end + padding + outer).max(floor);
    let new_band = band_for(end_after);
    let grows = new_band - old_band > ROUNDING_HU;
    let shrinks = moved
        && old_band - new_band > ROUNDING_HU
        && (old_band - band_for(end_before)).abs() <= ROUNDING_HU;
    if !grows && !shrinks {
        return None;
    }
    let (Ok(new_band), Ok(old_band), Ok(current_height)) = (
        i32::try_from(new_band),
        i32::try_from(old_band),
        u32::try_from(new_band - outer),
    ) else {
        return None;
    };
    let delta = new_band - old_band;
    let old_end = paragraph_flow_end(para);

    let para = &mut paragraphs[para_idx];
    for (index, seg) in para.line_segs.iter_mut().enumerate() {
        if seg.line_height == old_band {
            seg.line_height = new_band;
        }
        if index == row {
            seg.text_height = new_band;
            seg.baseline_distance = ((i64::from(seg.baseline_distance) * i64::from(new_band)
                + i64::from(old_band) / 2)
                / i64::from(old_band)) as i32;
        } else if index > row {
            seg.vertical_pos = seg.vertical_pos.saturating_add(delta);
        }
    }
    shift_source_positions(para, row + 1, delta);
    if let Some(Control::Shape(shape)) = para.controls.get_mut(control_idx) {
        set_current_height(shape, current_height);
    }
    Some(shift_following(paragraphs, para_idx + 1, old_end, delta))
}

/// 회전·기울임 없는 도형의 현재 높이를 바꾸고, 현재 높이에서 나온 세로 배율과 회전 중심,
/// 저장 변환 행렬 바이트를 같이 맞춘다.
fn set_current_height(shape: &mut ShapeObject, height: u32) {
    let attr = shape.shape_attr_mut();
    let old = attr.current_height;
    if old == height {
        return;
    }
    let ratio = |current: u32, original: u32| f64::from(current) / f64::from(original);
    let scaled = attr.original_height > 0
        && old > 0
        && (attr.render_sy - ratio(old, attr.original_height)).abs() <= 1e-3;
    let centred = i64::from(attr.rotation_center.y) == i64::from(old) / 2;
    attr.current_height = height;
    attr.current_height_was_zero = false;
    if scaled {
        attr.render_sy = ratio(height, attr.original_height);
        if !attr.raw_rendering.is_empty() {
            attr.raw_rendering = crate::serializer::control::serialize_affine_rendering(attr);
        }
    }
    if centred {
        attr.rotation_center.y = (height / 2) as i32;
    }
}

/// 한 문단 목록 안에서 `paragraphs[para_idx]`에 문단 기준으로 붙은 위아래 배치 표
/// (글자처럼 취급 아님)가 `declared`에서 `height`로 높이가 바뀌었을 때, 옛 표 아래 끝보다
/// 아래에 저장된 그 문단의 줄과 같은 저장 흐름의 뒤 문단 vpos를 같은 차이만큼 옮긴다.
/// 표 높이(sz)는 바꾸지 않는다. 옮긴 뒤 문단 번호 목록을 돌려주며, 옮길 것이 없으면 None이다.
pub(crate) fn move_block_below(
    paragraphs: &mut [Paragraph],
    para_idx: usize,
    control_idx: usize,
    declared: i64,
    height: i64,
) -> Option<Vec<usize>> {
    let para = paragraphs.get(para_idx)?;
    let Some(Control::Table(table)) = para.controls.get(control_idx) else {
        return None;
    };
    if table.common.treat_as_char
        || table.common.text_wrap != TextWrap::TopAndBottom
        || table.common.vert_rel_to != VertRelTo::Para
        || declared <= 0
    {
        return None;
    }
    let delta = i32::try_from(height - declared).ok()?;
    if i64::from(delta).abs() <= ROUNDING_HU {
        return None;
    }
    // 표 윗변은 앵커 문단 첫 줄에서 세로 오프셋만큼 내려온 자리다.
    let first = para.line_segs.first()?;
    let old_bottom =
        i64::from(first.vertical_pos) + i64::from(table.common.vertical_offset as i32) + declared;
    let below = |seg: &LineSeg| {
        seg.tag & LineSeg::TAG_IMPLEMENTATION_PROPERTY == 0
            && i64::from(seg.vertical_pos) >= old_bottom
    };
    let host_rows = para.line_segs.iter().position(below);
    let next_below = paragraphs
        .get(para_idx + 1)
        .and_then(|next| next.line_segs.first())
        .is_some_and(below);
    if host_rows.is_none() && !next_below {
        return None;
    }
    let old_end = paragraph_flow_end(&paragraphs[para_idx]);
    let para = &mut paragraphs[para_idx];
    if let Some(row) = host_rows {
        for seg in para.line_segs.iter_mut().skip(row) {
            seg.vertical_pos = seg.vertical_pos.saturating_add(delta);
        }
        shift_source_positions(para, row, delta);
        para.stored_flow_shifted = true;
    }
    if !next_below {
        return Some(Vec::new());
    }
    Some(shift_following(paragraphs, para_idx + 1, old_end, delta))
}

/// `from` 문단부터 같은 저장 흐름의 문단 vpos를 `delta`만큼 옮기고 옮긴 문단을 돌려준다.
/// 쪽·단 시작으로 vpos가 앞 문단 끝보다 작아지는 문단부터는 저장 좌표를 그대로 둔다.
fn shift_following(
    paragraphs: &mut [Paragraph],
    from: usize,
    mut previous_end: Option<i32>,
    delta: i32,
) -> Vec<usize> {
    let mut shifted = Vec::new();
    for (index, next) in paragraphs.iter_mut().enumerate().skip(from) {
        let Some(first) = next.line_segs.first() else {
            continue;
        };
        if previous_end.is_some_and(|end| first.vertical_pos < end) {
            break;
        }
        previous_end = paragraph_flow_end(next);
        next.stored_flow_shifted = true;
        for seg in &mut next.line_segs {
            seg.vertical_pos = seg.vertical_pos.saturating_add(delta);
        }
        shift_source_positions(next, 0, delta);
        shifted.push(index);
    }
    shifted
}

/// 한 단짜리 쪽의 첫 항목이 문단 첫 줄에서 시작하면 그 문단.
fn page_start_paragraph(page: &PageContent) -> Option<usize> {
    let [column] = page.column_contents.as_slice() else {
        return None;
    };
    match column.items.first()? {
        PageItem::FullParagraph { para_index } | PageItem::Table { para_index, .. } => {
            Some(*para_index)
        }
        PageItem::PartialParagraph {
            para_index,
            start_line: 0,
            ..
        } => Some(*para_index),
        _ => None,
    }
}

/// 저장 줄이 앞 문단 흐름에 이어 있으면 (첫 줄 vpos, 앞 문단 끝).
fn continues_previous(paragraphs: &[Paragraph], para_idx: usize) -> Option<(i32, i32)> {
    let first = paragraphs.get(para_idx)?.line_segs.first()?;
    let previous_end = paragraph_flow_end(paragraphs.get(para_idx.checked_sub(1)?)?)?;
    (first.tag & LineSeg::TAG_IMPLEMENTATION_PROPERTY == 0 && first.vertical_pos >= previous_end)
        .then_some((first.vertical_pos, previous_end))
}

/// HWPX 저장이 되돌려 쓰는 원본 vpos도 같은 줄만큼 옮긴다.
fn shift_source_positions(para: &mut Paragraph, from: usize, delta: i32) {
    if let Some(positions) = para.source_line_seg_vertical_pos.as_mut() {
        for position in positions.iter_mut().skip(from) {
            *position = position.saturating_add(delta);
        }
    }
}
