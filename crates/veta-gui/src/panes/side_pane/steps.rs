//! The Steps tab: applied steps.

use super::*;
use iced::widget::column;
use veta_core::display::type_name;
use veta_core::recipe::{Cell, Op};

/// Lines listed under an expanded step; the rest are counted.
const LISTED_LINES: usize = 200;
/// Width of the arrow that opens a step.
const TOGGLE_WIDTH: f32 = 18.0;
/// Longer tooltips take several lines.
const TIP_WIDTH: f32 = 260.0;

/// The applied steps list. Selecting a step shows the data after it.
pub(super) fn steps_pane<'a>(tab: &'a Tab, doc: &'a Document, ui: Ui) -> Element<'a, Message> {
    let t = ui.tokens;
    let steps = doc.steps();
    let evaluated = doc.evaluated_steps();
    let shown = tab.grid.preview().unwrap_or(evaluated).min(evaluated);
    let red = t.danger;
    // A filter shown is on the data these steps give: they stay as they
    // are until it is applied or cleared.
    let filtered = tab.grid.filter().is_some();

    let item = |index: Option<usize>,
                label: String,
                note: Option<(String, Color)>,
                expanded: Option<bool>| {
        // `index` is the step position; None is the source.
        let level = index.map_or(0, |i| i + 1);
        let selected = level == shown;
        let available = level <= evaluated;
        let color = if available { t.text } else { t.muted_text };
        let mut text_col = column![text(label).size(ui.small()).color(color)].spacing(2);
        if let Some((note, note_color)) = note {
            text_col = text_col.push(text(note).size(ui.small() - 1.0).color(note_color));
        }
        let mut select = button(text_col.width(Length::Fill))
            .width(Length::Fill)
            .padding([5, 8])
            .style(move |_theme: &Theme, status| {
                let mut style = subtle_button(t, status);
                if selected {
                    style.background = Some(Background::Color(Color {
                        a: 0.14,
                        ..t.selection
                    }));
                }
                style
            });
        if available {
            select = select.on_press(Message::PreviewStep(tab.id, level));
        }
        // Some steps open to list what they do; other lines keep the arrow's
        // room so labels line up.
        let toggle: Element<'a, Message> = match (index, expanded) {
            (Some(i), Some(open)) => {
                let glyph = if open {
                    Icon::ChevronDown
                } else {
                    Icon::ChevronRight
                };
                button(icon(glyph, ui.small()).color(t.muted_text))
                    .width(TOGGLE_WIDTH)
                    .padding([4, 2])
                    .style(move |_theme: &Theme, status| subtle_button(t, status))
                    .on_press(Message::ToggleStep(tab.id, i))
                    .into()
            }
            _ => iced::widget::Space::new().width(TOGGLE_WIDTH).into(),
        };
        let mut line = row![toggle, select].spacing(2).align_y(Alignment::Center);
        if let Some(i) = index {
            let small = |glyph: Icon, message: Option<Message>, tip: &str| {
                let message = message.filter(|_| !filtered);
                let color = if message.is_some() {
                    t.muted_text
                } else {
                    Color { a: 0.2, ..t.text }
                };
                let mut b = button(icon(glyph, ui.small()).color(color))
                    .padding([4, 5])
                    .style(move |_theme: &Theme, status| subtle_button(t, status));
                if let Some(message) = message {
                    b = b.on_press(message);
                }
                let tip = text(tr(match filtered {
                    true => "ST_MSG_FILTER_ON",
                    false => tip,
                }));
                iced::widget::tooltip(
                    b,
                    iced::widget::container(tip.size(ui.small() - 1.0)).max_width(TIP_WIDTH),
                    iced::widget::tooltip::Position::Top,
                )
                .padding(6)
                .style(move |_theme: &Theme| crate::ribbon::tooltip_style(t))
            };
            let editable = crate::app::step_dialog_supported(&steps[i]);
            line = line
                .push(small(
                    Icon::ChevronUp,
                    i.checked_sub(1).map(|up| Message::MoveStep(i, up)),
                    "ST_STEPS_MOVE_UP",
                ))
                .push(small(
                    Icon::ChevronDown,
                    (i + 1 < steps.len()).then_some(Message::MoveStep(i, i + 1)),
                    "ST_STEPS_MOVE_DOWN",
                ))
                .push(small(
                    Icon::Rename,
                    editable.then_some(Message::EditStep(i)),
                    "ST_STEPS_EDIT",
                ))
                .push(small(
                    Icon::Trash,
                    Some(Message::RemoveStep(i)),
                    "ST_STEPS_REMOVE",
                ));
        }
        line.into()
    };

    let mut list: Vec<Element<'a, Message>> = vec![item(None, tr("ST_STEPS_SOURCE"), None, None)];
    let status = doc.status();
    for (i, step) in steps.iter().enumerate() {
        let note = match &status {
            Status::Broken { step, error } if *step == i => {
                let error = crate::i18n::errors::error_text(error);
                let hint = tr("ST_STEPS_BROKEN_HINT");
                Some((format!("{error}\n{hint}"), red))
            }
            Status::Broken { step, .. } if i > *step => {
                Some((tr("ST_STEPS_NOT_EVALUATED"), t.muted_text))
            }
            Status::Computing { step } if *step == i => Some((tr("ST_PANE_COMPUTING"), t.primary)),
            Status::Computing { step } if i > *step => Some((tr("ST_STEPS_WAITING"), t.muted_text)),
            _ => None,
        };
        let details = step_details(step);
        let open = details.is_some() && tab.expanded_steps.contains(&i);
        let name = crate::i18n::model::step_name_in(doc, i, step);
        list.push(item(
            Some(i),
            format!("{i}. {name}"),
            note,
            details.as_ref().map(|_| open),
        ));
        if let Some((lines, more)) = details.filter(|_| open) {
            list.push(detail_lines(lines, more, ui));
        }
    }
    let mut content = column(list).spacing(2).padding([0, 8]);
    if steps.is_empty() {
        content = content.push(
            text(tr("ST_STEPS_EMPTY"))
                .size(ui.small())
                .color(t.muted_text),
        );
    }
    let footer_button = |label: &str, message: Option<Message>| {
        let mut b = button(text(tr(label)).size(ui.small()))
            .padding([4, 8])
            .style(move |_theme: &Theme, status| subtle_button(t, status));
        if let Some(message) = message {
            b = b.on_press(message);
        }
        b
    };
    let footer = row![
        footer_button(
            "ST_STEPS_SAVE_RECIPE",
            (!steps.is_empty()).then_some(Message::SaveRecipe)
        ),
        footer_button("ST_STEPS_LOAD_RECIPE", Some(Message::LoadRecipe)),
    ]
    .spacing(4)
    .padding([4, 8]);
    column![scrollable(content).height(Length::Fill), footer].into()
}

/// What an expanded step lists, and how many lines more there are: each
/// edit of an edit-cells step (column, row and new value), and each column
/// a step converts, with its new type. `None` for the other steps.
pub(crate) fn step_details(step: &Op) -> Option<(Vec<String>, usize)> {
    let edit = |cell: &Cell| {
        let value = cell.value.as_deref().unwrap_or("null");
        tr_with(
            "ST_STEPS_EDIT_LINE",
            &[
                ("column", &cell.column),
                ("n", &cell.row),
                ("value", &abbreviate(value, 40)),
            ],
        )
    };
    let (lines, all): (Vec<String>, usize) = match step {
        Op::Set { cells } => (
            cells.iter().take(LISTED_LINES).map(edit).collect(),
            cells.len(),
        ),
        Op::CastColumns { casts } => (
            casts
                .iter()
                .take(LISTED_LINES)
                .map(|c| format!("{} → {}", c.column, type_name(&c.to)))
                .collect(),
            casts.len(),
        ),
        _ => return None,
    };
    let more = all - lines.len();
    Some((lines, more))
}

/// The lines under an expanded step, saying how many `more` there are.
fn detail_lines<'a>(lines: Vec<String>, more: usize, ui: Ui) -> Element<'a, Message> {
    let t = ui.tokens;
    let more = (more > 0).then(|| tr_with("ST_STEPS_MORE_LINES", &[("n", &more)]));
    let lines = lines.into_iter().chain(more).map(|label| {
        text(label)
            .size(ui.small() - 1.0)
            .color(t.muted_text)
            .wrapping(text::Wrapping::None)
            .into()
    });
    column(lines).spacing(2).padding([2, 30]).into()
}
