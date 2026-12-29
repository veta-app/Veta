//! Writer settings used when saving.

use super::*;
use crate::platform::icon::{Icon, icon};
use iced::widget::column;
use veta_core::io::LeafColumn;

/// A compression level choice: `None` is the codec's default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Level(pub Option<i32>);

impl Level {
    /// Levels offered for `compression` (empty if it takes none).
    pub fn choices(compression: Compression) -> Vec<Level> {
        let mut choices = vec![Level(None)];
        if let Some(range) = compression.level_range() {
            choices.extend(range.map(|l| Level(Some(l))));
        }
        choices
    }
}

impl std::fmt::Display for Level {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            Some(level) => write!(f, "{level}"),
            None => f.write_str(&tr("ST_COMMON_DEFAULT")),
        }
    }
}

/// Edit the settings used when saving: file-wide settings, defaults for new
/// columns, and per-column settings.
#[derive(Debug, Clone, PartialEq)]
pub struct WriterDialog {
    settings: WriterSettings,
    /// Leaf columns, in order.
    columns: Vec<LeafColumn>,
    row_group: String,
    error: Option<String>,
}

/// The columns a line of the dialog sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriterLine {
    /// Every column, and the defaults for new ones with them (#332).
    All,
    /// The defaults for columns added later.
    New,
    Column(usize),
}

#[derive(Debug, Clone)]
pub enum WriterMessage {
    Version(FormatVersion),
    RowGroup(String),
    Compression(WriterLine, Compression),
    Level(WriterLine, Level),
    Encoding(usize, Encoding),
    Dictionary(WriterLine, bool),
    Statistics(WriterLine, StatisticsLevel),
    Bloom(WriterLine, bool),
    Apply,
    Cancel,
}

impl WriterDialog {
    pub fn new(settings: WriterSettings, columns: Vec<LeafColumn>) -> Self {
        Self {
            row_group: settings.max_row_group_rows.to_string(),
            settings,
            columns,
            error: None,
        }
    }

    /// Handles a message. Returns the command to run on apply.
    pub fn update(&mut self, message: WriterMessage) -> Option<Command> {
        match message {
            WriterMessage::Version(v) => self.settings.format_version = v,
            WriterMessage::RowGroup(text) => self.row_group = text,
            WriterMessage::Compression(i, c) => self.edit(i, |s| {
                // Keep the level when switching between codecs that take one.
                let level = s
                    .compression
                    .level()
                    .filter(|l| c.level_range().is_some_and(|r| r.contains(l)));
                s.compression = c.with_level(level);
            }),
            WriterMessage::Level(i, level) => {
                self.edit(i, |s| s.compression = s.compression.with_level(level.0));
            }
            // An encoding is used only without the dictionary (#310): choosing
            // one turns the dictionary off, and turning it on goes back to plain.
            WriterMessage::Encoding(i, e) => self.edit(WriterLine::Column(i), |s| {
                s.encoding = e;
                if e != Encoding::Plain {
                    s.dictionary = false;
                }
            }),
            WriterMessage::Dictionary(i, on) => self.edit(i, |s| {
                s.dictionary = on;
                if on {
                    s.encoding = Encoding::Plain;
                }
            }),
            WriterMessage::Statistics(i, level) => self.edit(i, |s| s.statistics = level),
            WriterMessage::Bloom(i, on) => self.edit(i, |s| s.bloom_filter = on),
            WriterMessage::Cancel => {}
            WriterMessage::Apply => match self.row_group.trim().parse::<usize>() {
                Ok(rows) if rows > 0 => {
                    let mut settings = self.settings.clone();
                    settings.max_row_group_rows = rows;
                    return Some(Command::SetWriterSettings(settings));
                }
                _ => self.error = Some(tr("ST_SETTINGS_ROW_GROUP_INVALID")),
            },
        }
        None
    }

    fn column_settings(&self, i: usize) -> ColumnSettings {
        match self.columns.get(i) {
            Some(leaf) => *self.settings.column(&leaf.path),
            None => self.settings.default_column,
        }
    }

    /// What `get` gives for `line`: for all columns, `None` when they
    /// differ.
    fn shown<T: PartialEq>(
        &self,
        line: WriterLine,
        get: impl Fn(&ColumnSettings) -> T,
    ) -> Option<T> {
        let first = match line {
            WriterLine::New => return Some(get(&self.settings.default_column)),
            WriterLine::Column(i) => return Some(get(&self.column_settings(i))),
            WriterLine::All => get(&self.column_settings(0)),
        };
        (1..self.columns.len())
            .all(|i| get(&self.column_settings(i)) == first)
            .then_some(first)
    }

    fn edit(&mut self, line: WriterLine, change: impl Fn(&mut ColumnSettings)) {
        let columns = match line {
            WriterLine::All => 0..self.columns.len(),
            WriterLine::New => 0..0,
            WriterLine::Column(i) => i..(i + 1).min(self.columns.len()),
        };
        for leaf in &self.columns[columns] {
            let mut column = *self.settings.column(&leaf.path);
            change(&mut column);
            let set = &mut self.settings.columns;
            match set.iter_mut().find(|(p, _)| *p == leaf.path) {
                Some((_, existing)) => *existing = column,
                None => set.push((leaf.path.clone(), column)),
            }
        }
        // After the columns, which may take their settings from it.
        if matches!(line, WriterLine::All | WriterLine::New) {
            change(&mut self.settings.default_column);
        }
    }

    pub fn view(&self, tokens: Tokens) -> Element<'_, WriterMessage> {
        const NAME: f32 = 155.0;
        const COMPRESSION: f32 = 145.0;
        const LEVEL: f32 = 90.0;
        const ENCODING: f32 = 185.0;
        const STATISTICS: f32 = 105.0;
        const FLAG: f32 = 100.0;

        let header = row![
            text(tr("ST_DLG_WRITER_COLUMN")).width(NAME),
            term("ST_SETTINGS_COMPRESSION", tokens).width(COMPRESSION),
            term("ST_DLG_WRITER_LEVEL", tokens).width(LEVEL),
            term("ST_DLG_WRITER_ENCODING", tokens).width(ENCODING),
            term("ST_SETTINGS_DICTIONARY", tokens).width(FLAG),
            term("ST_SETTINGS_STATISTICS", tokens).width(STATISTICS),
            term("ST_DLG_WRITER_BLOOM", tokens).width(FLAG),
        ]
        .spacing(8);

        // A box that isn't ticked for every column says so when it is for
        // some.
        let flag = |on: Option<bool>, message: fn(WriterLine, bool) -> WriterMessage, line| {
            let mut flag =
                row![checkbox(on.unwrap_or(false)).on_toggle(move |on| message(line, on))]
                    .spacing(5)
                    .align_y(Alignment::Center);
            if on.is_none() {
                flag = flag.push(
                    text(tr("ST_DLG_WRITER_MIXED"))
                        .size(crate::fonts::scaled(12.0))
                        .color(tokens.muted_text),
                );
            }
            iced::widget::container(flag).width(FLAG)
        };
        let settings_row = |line: WriterLine, label: String, encodings: Vec<Encoding>| {
            let compression = self.shown(line, |s| s.compression.without_level());
            let encoding: Element<'_, WriterMessage> = match line {
                WriterLine::Column(i) => {
                    pick_list(encodings, self.shown(line, |s| s.encoding), move |e| {
                        WriterMessage::Encoding(i, e)
                    })
                    .width(ENCODING)
                    .into()
                }
                // Which ones there are depends on the column's type.
                WriterLine::All => text("—").width(ENCODING).into(),
                WriterLine::New => text("plain")
                    .width(ENCODING)
                    .color(tokens.muted_text)
                    .into(),
            };
            row![
                text(label).width(NAME),
                pick_list(Compression::CHOICES, compression, move |c| {
                    WriterMessage::Compression(line, c)
                })
                .placeholder(tr("ST_DLG_WRITER_MIXED"))
                .width(COMPRESSION),
                level_picker(
                    compression.unwrap_or(Compression::Uncompressed),
                    self.shown(line, |s| Level(s.compression.level())),
                    LEVEL,
                    move |l| WriterMessage::Level(line, l)
                ),
                encoding,
                flag(
                    self.shown(line, |s| s.dictionary),
                    WriterMessage::Dictionary,
                    line
                ),
                pick_list(
                    StatisticsLevel::ALL,
                    self.shown(line, |s| s.statistics),
                    move |l| WriterMessage::Statistics(line, l)
                )
                .placeholder(tr("ST_DLG_WRITER_MIXED"))
                .width(STATISTICS),
                flag(
                    self.shown(line, |s| s.bloom_filter),
                    WriterMessage::Bloom,
                    line
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
        };

        let mut columns = column![].spacing(6);
        for (i, leaf) in self.columns.iter().enumerate() {
            columns = columns.push(settings_row(
                WriterLine::Column(i),
                leaf.name.clone(),
                Encoding::choices_for(&leaf.data_type),
            ));
        }
        let rule = || {
            iced::widget::rule::horizontal(1).style(move |_theme: &Theme| {
                iced::widget::rule::Style {
                    color: tokens.border,
                    radius: 0.0.into(),
                    fill_mode: iced::widget::rule::FillMode::Full,
                    snap: true,
                }
            })
        };

        let mut body = column![
            text(tr("ST_DLG_WRITER_TITLE")).size(crate::fonts::scaled(20.0)),
            text(tr("ST_DLG_WRITER_NOTE")).color(tokens.muted_text),
            row![
                term("ST_SETTINGS_FORMAT_VERSION", tokens).width(NAME),
                pick_list(
                    FormatVersion::ALL,
                    Some(self.settings.format_version),
                    WriterMessage::Version
                )
                .width(COMPRESSION),
                Space::new().width(24),
                term("ST_SETTINGS_ROW_GROUP", tokens),
                text_input("1048576", &self.row_group)
                    .on_input(WriterMessage::RowGroup)
                    .width(140),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            text(tr("ST_DLG_WRITER_COLUMNS")).size(crate::fonts::scaled(16.0)),
            header,
            settings_row(WriterLine::All, tr("ST_DLG_WRITER_ALL_COLUMNS"), Vec::new()),
            rule(),
            scrollable(columns.padding(iced::Padding::ZERO.right(16))).height(Length::Fixed(220.0)),
            rule(),
            settings_row(WriterLine::New, tr("ST_DLG_WRITER_NEW_COLUMNS"), Vec::new()),
            text(tr("ST_DLG_WRITER_NESTED_NOTE"))
                .size(crate::fonts::scaled(13.0))
                .color(tokens.muted_text),
        ]
        .spacing(12);
        if let Some(error) = &self.error {
            body = body.push(text(error).style(iced::widget::text::danger));
        }
        body = body.push(buttons(
            "ST_COMMON_APPLY",
            WriterMessage::Cancel,
            WriterMessage::Apply,
        ));
        card(body.into(), tokens, 980.0)
    }
}

/// The label `tag` of a Parquet setting, explained (tag `<tag>_HELP`) when
/// pointed at; an icon tells there is something to read.
pub fn term<'a, M: 'a>(tag: &str, tokens: Tokens) -> iced::widget::Container<'a, M> {
    let small = crate::fonts::scaled(13.0);
    let label = row![
        text(tr(tag)),
        icon(Icon::Info, small).color(tokens.muted_text)
    ]
    .spacing(5)
    .align_y(Alignment::Center);
    let help = text(tr(&format!("{tag}_HELP"))).size(small);
    let tip = iced::widget::tooltip(
        label,
        iced::widget::container(help).max_width(440.0),
        iced::widget::tooltip::Position::Bottom,
    )
    .padding(8)
    .style(move |_theme: &Theme| crate::ribbon::tooltip_style(tokens));
    iced::widget::container(tip)
}

/// A level pick list for `compression`, or a dash for codecs without
/// levels; no `level` when columns differ.
pub fn level_picker<'a, M: Clone + 'a>(
    compression: Compression,
    level: Option<Level>,
    width: f32,
    on_pick: impl Fn(Level) -> M + 'a,
) -> Element<'a, M> {
    if compression.level_range().is_none() {
        return iced::widget::container(text("—"))
            .width(width)
            .align_y(Alignment::Center)
            .into();
    }
    pick_list(Level::choices(compression), level, on_pick)
        .placeholder(tr("ST_DLG_WRITER_MIXED"))
        .width(width)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaf(name: &str, data_type: DataType) -> LeafColumn {
        LeafColumn {
            path: name.into(),
            name: name.into(),
            column: name.into(),
            data_type,
        }
    }

    #[test]
    fn writer_dialog_edits_columns_and_defaults() {
        let mut settings = WriterSettings::default();
        settings
            .columns
            .push(("a".into(), ColumnSettings::default()));
        let mut dialog = WriterDialog::new(
            settings,
            vec![leaf("a", DataType::Int64), leaf("b", DataType::Utf8)],
        );
        dialog.update(WriterMessage::Compression(
            WriterLine::Column(0),
            Compression::Zstd(None),
        ));
        dialog.update(WriterMessage::Encoding(1, Encoding::DeltaByteArray));
        dialog.update(WriterMessage::Dictionary(WriterLine::New, false));
        dialog.update(WriterMessage::Version(FormatVersion::V1));
        dialog.update(WriterMessage::RowGroup("x".into()));
        assert_eq!(dialog.update(WriterMessage::Apply), None);
        assert!(dialog.error.is_some());
        dialog.update(WriterMessage::RowGroup("5000".into()));
        let Some(Command::SetWriterSettings(s)) = dialog.update(WriterMessage::Apply) else {
            panic!("expected settings");
        };
        assert_eq!(s.max_row_group_rows, 5000);
        assert_eq!(s.format_version, FormatVersion::V1);
        assert_eq!(s.column("a").compression, Compression::Zstd(None));
        assert_eq!(s.column("b").encoding, Encoding::DeltaByteArray);
        assert!(
            !s.column("b").dictionary,
            "an encoding turns the dictionary off"
        );
        assert!(!s.default_column.dictionary);
        assert_eq!(s.columns.len(), 2);
    }

    #[test]
    fn compression_levels() {
        let mut dialog =
            WriterDialog::new(WriterSettings::default(), vec![leaf("a", DataType::Int64)]);
        dialog.update(WriterMessage::Compression(
            WriterLine::Column(0),
            Compression::Zstd(None),
        ));
        dialog.update(WriterMessage::Level(WriterLine::Column(0), Level(Some(7))));
        assert_eq!(
            dialog.column_settings(0).compression,
            Compression::Zstd(Some(7))
        );
        // Gzip takes 0-9: the level carries over; Brotli then keeps it too.
        dialog.update(WriterMessage::Compression(
            WriterLine::Column(0),
            Compression::Gzip(None),
        ));
        assert_eq!(
            dialog.column_settings(0).compression,
            Compression::Gzip(Some(7))
        );
        dialog.update(WriterMessage::Compression(
            WriterLine::Column(0),
            Compression::Snappy,
        ));
        assert_eq!(dialog.column_settings(0).compression, Compression::Snappy);
        assert_eq!(Level::choices(Compression::Zstd(None)).len(), 23);
        assert_eq!(Level::choices(Compression::Snappy), vec![Level(None)]);
    }

    #[test]
    fn all_columns_change_at_once() {
        let mut dialog = WriterDialog::new(
            WriterSettings::default(),
            vec![leaf("a", DataType::Int64), leaf("b", DataType::Utf8)],
        );
        let compression = |d: &WriterDialog| d.shown(WriterLine::All, |s| s.compression);
        assert_eq!(compression(&dialog), Some(Compression::Snappy));
        dialog.update(WriterMessage::Compression(
            WriterLine::Column(1),
            Compression::Zstd(None),
        ));
        assert_eq!(compression(&dialog), None, "they differ");

        dialog.update(WriterMessage::Compression(
            WriterLine::All,
            Compression::Zstd(None),
        ));
        dialog.update(WriterMessage::Level(WriterLine::All, Level(Some(9))));
        dialog.update(WriterMessage::Bloom(WriterLine::All, true));
        assert_eq!(compression(&dialog), Some(Compression::Zstd(Some(9))));
        let Some(Command::SetWriterSettings(s)) = dialog.update(WriterMessage::Apply) else {
            panic!("expected settings");
        };
        // New columns follow; what wasn't changed stays.
        for column in [s.column("a"), s.column("b"), &s.default_column] {
            assert_eq!(column.compression, Compression::Zstd(Some(9)));
            assert!(column.bloom_filter && column.dictionary);
        }
    }
}
