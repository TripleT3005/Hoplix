use std::ops::Range;

use iced::widget::scrollable::Viewport;
use iced::widget::{Column, Container, Space, container};
use iced::{Alignment, Element, Length};

// Constants

pub(super) const ROW_PADDING: [u16; 2] = [3, 8];
pub(super) const SCROLLBAR_GAP: f32 = 12.0;
// Every row has the same height so that only the rows in view need to be built.
pub(super) const ROW_HEIGHT: f32 = 24.0;
// Extra rows above and below the view keep fast scrolling from showing gaps.
const OVERSCAN_ROWS: usize = 10;
// Window height assumed until the list has reported its viewport.
const FALLBACK_VIEW_HEIGHT: f32 = 2400.0;

// Rows

pub(super) fn row_box<'a, Message>(
    content: impl Into<Element<'a, Message>>,
) -> Container<'a, Message> {
    container(content)
        .padding([0, ROW_PADDING[1]])
        .width(Length::Fill)
        .height(ROW_HEIGHT)
        .align_y(Alignment::Center)
}

pub(super) fn windowed<'a, Message: 'a>(
    count: usize,
    viewport: Option<&Viewport>,
    row: impl FnMut(usize) -> Element<'a, Message>,
) -> Column<'a, Message> {
    let view = viewport.map(|viewport| (viewport.absolute_offset().y, viewport.bounds().height));
    let shown = rows_in_view(view, count);
    let above = shown.start as f32 * ROW_HEIGHT;
    let below = (count - shown.end) as f32 * ROW_HEIGHT;
    Column::new()
        .push(Space::new().height(above))
        .extend(shown.map(row))
        .push(Space::new().height(below))
}

fn rows_in_view(view: Option<(f32, f32)>, count: usize) -> Range<usize> {
    let (offset, height) = view.unwrap_or((0.0, FALLBACK_VIEW_HEIGHT));
    let shown = (height / ROW_HEIGHT).ceil() as usize + 2 * OVERSCAN_ROWS;
    let first = ((offset / ROW_HEIGHT) as usize)
        .saturating_sub(OVERSCAN_ROWS)
        .min(count.saturating_sub(shown));
    first..(first + shown).min(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_rows_in_view_and_a_margin_are_built() {
        let view_rows = 10;
        let height = view_rows as f32 * ROW_HEIGHT;
        let shown = view_rows + 2 * OVERSCAN_ROWS;
        assert_eq!(rows_in_view(Some((0.0, height)), 1_000), 0..shown);
        assert_eq!(
            rows_in_view(Some((500.0 * ROW_HEIGHT, height)), 1_000),
            490..490 + shown
        );
        assert_eq!(
            rows_in_view(Some((995.0 * ROW_HEIGHT, height)), 1_000),
            1_000 - shown..1_000
        );
        assert_eq!(rows_in_view(Some((0.0, height)), 5), 0..5);
    }

    #[test]
    fn stale_offsets_past_the_end_still_show_the_last_rows() {
        let height = 10.0 * ROW_HEIGHT;
        let shown = 10 + 2 * OVERSCAN_ROWS;
        assert_eq!(rows_in_view(Some((1e6, height)), 100), 100 - shown..100);
        assert_eq!(rows_in_view(Some((1e6, height)), 3), 0..3);
    }

    #[test]
    fn without_a_viewport_a_tall_window_is_filled() {
        let rows = rows_in_view(None, 10_000);
        assert_eq!(rows.start, 0);
        assert!(rows.len() as f32 * ROW_HEIGHT >= FALLBACK_VIEW_HEIGHT);
    }
}
