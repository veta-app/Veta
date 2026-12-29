//! The Statistics tab.

use super::*;
use iced::widget::column;

/// Width of a column's card without its padding.
const CARD_WIDTH: f32 = super::SIDE_PANE_WIDTH - 2.0 * (12.0 + 8.0);
/// Average width of a character, in font sizes.
const CHARACTER_WIDTH: f32 = 0.6;

/// What the statistics tab shows.
#[derive(Debug, Default)]
pub struct StatsView {
    /// Per selected column: its statistics so far, and whether they are only
    /// the quick ones from the file's footer (or none yet).
    pub columns: Vec<(String, Option<ColumnStats>, bool)>,
    /// Progress of the pass computing the missing ones.
    pub progress: Option<f32>,
    /// Why statistics can't be computed right now.
    pub waiting: Option<String>,
}

/// The labels at the ends of the plot of `stats`: its smallest and largest
/// values, timestamps on different days without the time (#323).
fn range_labels(stats: &ColumnStats) -> [String; 2] {
    let [low, high] = [&stats.min, &stats.max].map(|v| {
        v.as_ref()
            .map(veta_fmt::format_stat_value)
            .unwrap_or_default()
    });
    if let (Some((first, _)), Some((last, _))) = (low.split_once('T'), high.split_once('T'))
        && first != last
        && stats
            .min
            .as_ref()
            .is_some_and(|v| matches!(v.data_type(), DataType::Timestamp(..)))
    {
        return [first.to_owned(), last.to_owned()];
    }
    [low, high]
}

/// Statistics of the selected columns.
pub(super) fn stats_pane<'a>(view: StatsView, ui: Ui) -> Element<'a, Message> {
    use veta_fmt::{
        format_distinct, format_float, format_median, format_quartiles, format_stat_value,
        format_std_dev,
    };
    let t = ui.tokens;
    let mut content = column![].spacing(10).padding([0, 12]);
    if let Some(reason) = view.waiting {
        content = content.push(text(reason).size(ui.small()).color(t.muted_text));
    }
    content = content.push(
        button(text(tr("ST_STATS_SUMMARY_OPEN")).size(ui.small()))
            .style(button::secondary)
            .padding([3, 8])
            .on_press(Message::OpenSummary),
    );
    if view.columns.is_empty() {
        content = content.push(
            text(tr("ST_STATS_SELECT"))
                .size(ui.small())
                .color(t.muted_text),
        );
    }
    if let Some(progress) = view.progress {
        content = content.push(
            column![
                text(format!(
                    "{} {:.0}%",
                    tr("ST_PANE_COMPUTING"),
                    progress * 100.0
                ))
                .size(ui.small())
                .color(t.muted_text),
                progress_bar(0.0..=1.0, progress).girth(4),
            ]
            .spacing(4),
        );
    }
    let pending = "…".to_owned();
    for (name, stats, partial) in view.columns {
        let mut card = column![
            row![
                text(name).size(ui.size).font(bold()).width(Length::Fill),
                text(
                    stats
                        .as_ref()
                        .map(|s| s.type_name.clone())
                        .unwrap_or_default()
                )
                .size(ui.small())
                .color(t.muted_text),
            ]
            .align_y(Alignment::Center)
        ]
        .spacing(3);
        let line = |label: &str, value: Option<String>| {
            row![
                text(tr(label))
                    .size(ui.small())
                    .color(t.muted_text)
                    .width(90),
                text(value.unwrap_or_else(|| "—".into())).size(ui.small()),
            ]
        };
        let (count, nulls, distinct, min, max, mean, sd) = match &stats {
            Some(s) => {
                let percent = if s.count > 0 {
                    format!(" ({:.1}%)", s.nulls as f64 * 100.0 / s.count as f64)
                } else {
                    String::new()
                };
                let later = |v: Option<String>| if partial { Some(pending.clone()) } else { v };
                (
                    // Values that aren't null, as the CLI and pandas (#322).
                    Some(s.count.saturating_sub(s.nulls).to_string()),
                    Some(format!("{}{percent}", s.nulls)),
                    later(format_distinct(s)),
                    s.min.as_ref().map(format_stat_value),
                    s.max.as_ref().map(format_stat_value),
                    later(s.mean.as_ref().map(format_stat_value)),
                    later(s.std_dev.as_ref().map(format_std_dev)),
                )
            }
            None => {
                let p = Some(pending.clone());
                (
                    p.clone(),
                    p.clone(),
                    p.clone(),
                    p.clone(),
                    p.clone(),
                    p.clone(),
                    p,
                )
            }
        };
        card = card
            .push(line("ST_STATS_COUNT", count))
            .push(line("ST_STATS_NULLS", nulls))
            .push(line("ST_STATS_DISTINCT", distinct))
            .push(line("ST_STATS_MIN", min))
            .push(line("ST_STATS_MAX", max))
            .push(line("ST_STATS_MEAN", mean))
            .push(line("ST_STATS_STD_DEV", sd));
        if let Some(s) = stats.as_ref().filter(|s| s.quartiles.is_some()) {
            let later = |v: Option<String>| if partial { Some(pending.clone()) } else { v };
            card = card
                .push(line("ST_STATS_MEDIAN", later(format_median(s))))
                .push(line("ST_STATS_QUARTILES", later(format_quartiles(s))));
        }
        if let Some(s) = stats
            .as_ref()
            .filter(|s| !partial && !s.top_values.is_empty())
        {
            card = card.push(
                text(tr("ST_STATS_TOP"))
                    .size(ui.small())
                    .color(t.muted_text),
            );
            for top in s.top_values.iter().take(5) {
                let mark = if s.top_estimated { "~" } else { "" };
                card = card.push(row![
                    text(veta_fmt::abbreviate(&format_stat_value(&top.value), 40))
                        .size(ui.small())
                        .width(Length::Fill),
                    text(format!("{mark}{}", top.count)).size(ui.small()),
                ]);
            }
        }
        if let Some((s, d)) = stats
            .as_ref()
            .and_then(|s| Some((s, s.distribution.as_ref()?)))
            .filter(|_| !partial)
        {
            let [low, high] = range_labels(s);
            // Side by side where they fit, else one under the other.
            let room = CARD_WIDTH / (ui.small() * CHARACTER_WIDTH);
            let fits = ((low.chars().count() + high.chars().count() + 2) as f32) < room;
            let label = |v: String| text(v).size(ui.small()).color(t.muted_text);
            let left = container(label(low)).width(Length::Fill);
            let labels: Element<'a, Message> = match fits {
                true => row![left, label(high)].into(),
                false => column![left, container(label(high)).align_right(Length::Fill)].into(),
            };
            card = card.push(
                column![super::plot::distribution_plot(d, t), labels,]
                    .spacing(2)
                    .padding([6, 0]),
            );
        }
        if let Some(l) = stats.as_ref().and_then(|s| s.lengths.as_ref()) {
            let value = tr_with(
                "ST_STATS_LENGTH_VALUE",
                &[
                    ("min", &l.min),
                    ("max", &l.max),
                    ("mean", &format_float(l.mean)),
                ],
            );
            card = card.push(line("ST_STATS_LENGTH", (!partial).then_some(value)));
        }
        content = content.push(container(card).padding(8).width(Length::Fill).style(
            move |_theme: &Theme| {
                container::Style::default()
                    .background(t.surface)
                    .border(Border {
                        color: t.border,
                        width: 1.0,
                        radius: 6.0.into(),
                    })
            },
        ));
    }
    scrollable(content).height(Length::Fill).into()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use veta_core::arrow::array::{ArrayRef, RecordBatch, TimestampSecondArray};
    use veta_core::stats::StatsJob;

    use super::*;

    #[test]
    fn timestamps_on_different_days_are_labelled_by_day() {
        let labels = |seconds: Vec<i64>| {
            let at: ArrayRef = Arc::new(TimestampSecondArray::from(seconds));
            let batch = RecordBatch::try_from_iter([("at", at)]).unwrap();
            let frame =
                veta_core::DataFrame::from_batches(batch.schema(), vec![batch.clone()]).unwrap();
            let stats = StatsJob::new(frame, vec![])
                .unwrap()
                .run(&mut |_| true)
                .unwrap();
            range_labels(&stats[0])
        };
        assert_eq!(labels(vec![0, 3 * 86_400]), ["1970-01-01", "1970-01-04"]);
        assert_eq!(
            labels(vec![0, 90]),
            ["1970-01-01T00:00:00", "1970-01-01T00:01:30"]
        );
    }
}
