//! Runs the GUI scenarios in `tests/scenarios/gui` (#293): what a user does
//! in the app, one command per `$` line, and what the app must show after
//! it. Messages go through `App::update` as the window sends them; work the
//! app does on other threads (steps, statistics, saving) is run in place
//! after each command. See `veta_testkit::scenario` for the file format.
//!
//! Commands (rows and steps count from 0, as on screen; columns by name):
//! - `open FILE…`: open files as tabs, as from the file manager (Parquet,
//!   or JSON and JSON lines, imported; CSV goes through `import`).
//! - `show [FIRST-LAST]`: the table of the active tab (rows in sight, at
//!   most 15, or the rows given).
//! - `status`: title, row count, banners, the cell editor's error.
//! - `steps`: the applied steps as the Steps pane names them, with what
//!   those open there list.
//! - `select ROW COLUMN`, `rows FIRST[-LAST]`, `columns FIRST[-LAST]`:
//!   click a cell, row numbers or column headers.
//! - `type TEXT`: start typing in the selected cell; `key NAME`: Enter,
//!   Escape, Delete, Backspace, F2, Up, Down, Left, Right, Home,
//!   End, Ctrl+Z, Ctrl+Y, Ctrl+- (delete rows), Ctrl++ (insert rows),
//!   Ctrl+Space and Shift+Space (select the column or row), Shift+F10
//!   (the menu, which Up, Down, Home, End and Enter then work), …
//! - `click ACTION`: a ribbon button (`SortAscending`, `Undo`, …); fails
//!   if the button is greyed out.
//! - `fill [N] FIELD [VALUE…]`: set a field of the open dialog (of its
//!   condition or sort key N, from 1), e.g. `fill column city`,
//!   `fill 2 op Greater`, `fill add`; `\s` in VALUE is a space (`fill find
//!   \s\s`); `ok`: its Apply (OK) button.
//! - `paste TEXT`: paste TEXT (`\t` between cells, `\n` between rows)
//!   into the selection; `cut`: Ctrl+X.
//! - `import FILE`: Import a CSV file; its dialog takes `fill` (delimiter,
//!   decimal, `fill N type T`, date-format, on-error, header) and `ok`,
//!   which also runs the import (values that didn't fit are its output).
//! - `clear-filter`: the filter bar's Clear.
//! - `remove-step N`, `move-step N M`, `edit-step N`: the Steps pane's
//!   buttons; `preview-step N|source`: click step N to see the data
//!   after it, or the source; `confirm yes|no`: answer its question.
//! - `expand COLUMN`, `collapse COLUMN`: show a struct's fields as
//!   sub-columns (view only), or fold them back (COLUMN: a sub-column).
//! - `cell`: the selected cell's text, as the formula bar shows it.
//! - `menu ITEM [cell|item|entry|field|rows|blank|COLUMN]`: right-click (on
//!   the selected cell by default; `blank`: the empty area) and pick ITEM
//!   (`ClearCell`, `AddField`, `AddRow`, …).
//! - `save [FILE]`: Save, or Save As to FILE; `file-info FILE`: a saved
//!   file's metadata and writer settings, read back.
//! - In the Metadata dialog: `fill scope N` (0 the file, N column N),
//!   `fill N key K`, `fill N value V`, `fill add`, `fill N remove`. In
//!   Writer Settings: `fill version V1|V2`, `fill row-group N`, and
//!   `fill [N|all] compression|dictionary|statistics|bloom|encoding VALUE`
//!   (column N, every column, or without either the defaults for new ones).
//! - `save-recipe FILE`, `load-recipe FILE`; `recipe replace|append|cancel`
//!   answers whether a loaded recipe replaces the steps; `cat FILE` prints a
//!   file.
//! - `make-big FILE ROWS`: write the big sales table
//!   (`veta_testkit::fixtures::big_sales`); `rm FILE…`: delete files;
//!   `memory SIZE`: the memory budget, as in Settings (`256M`); `source`:
//!   whether the active file is in memory or read as needed.
//!
//! - `close`: close the active tab (prints the question if it asks about
//!   unsaved changes); `answer save|discard|cancel`: answer it; `tabs`:
//!   the open tabs, the active one marked `>`.
//! - `same FILE`: whether FILE, as the app wrote it, is the same as
//!   `tests/scenarios/files/FILE` (except its `created_with` line, the
//!   app's version), for other scenarios to use; `VETA_BLESS=1` writes it
//!   there.
//!
//! The scenarios in `tests/scenarios/gui-large` work on a 2 GB file: they
//! only run when asked (`cargo test --release -p veta-gui --lib
//! gui_large_scenarios -- --ignored`), as the QA workflow does
//! (scripts/qa/test.sh).

use super::*;
use crate::dialogs::{
    CastDialog, CastMessage, CastTarget, CollectMessage, ColumnMessage, CombineMessage,
    CustomMessage, DecimalMark, Delimiter, Direction, FilterMessage, FormatMessage, ImportMessage,
    Matching, MergeMessage, Nulls, Quote, ReplaceDialog, ReplaceMessage, RowPlace, RowsMessage,
    ScopeChoice, Separator, SortMessage, SplitKeep, SplitMessage, SplitMode, TypeChoice,
    TypeOption, TypeStep, TypesMessage, WriterLine, WriterMessage,
};
use crate::document::FilterOp;
use std::fmt::Write as _;
use veta_core::transforms::cast::OnError;
use veta_core::transforms::text::TextOp;
use veta_core::{Compression, Encoding, FormatVersion, StatisticsLevel};
use veta_testkit::scenario::{self, Outcome, split_words};

#[test]
fn gui_scenarios() {
    run_dir("gui");
}

#[test]
#[ignore = "writes a 2 GB file; the QA workflow runs it"]
fn gui_large_scenarios() {
    run_dir("gui-large");
}

fn run_dir(name: &str) {
    scenario::run_all(
        &scenario::root().join(name),
        |_| app(),
        |app, dir, step| {
            let words = command_words(&step.command);
            let errors_before = app.errors.len();
            // An import reports values that didn't fit in a banner: output,
            // not a failure.
            let importing = words.first().is_some_and(|w| w == "ok")
                && matches!(app.dialog, Some(Dialog::Import(_)));
            match run(app, dir, &words) {
                Ok(output) => {
                    settle(app);
                    // A command that ends in an error banner failed.
                    let new_errors = &app.errors[errors_before.min(app.errors.len())..];
                    if importing && app.opening.is_empty() {
                        Outcome {
                            failed: false,
                            output: new_errors.iter().map(|e| format!("{e}\n")).collect(),
                        }
                    } else if new_errors.is_empty() {
                        Outcome {
                            failed: false,
                            output,
                        }
                    } else {
                        Outcome {
                            failed: true,
                            output: format!(
                                "{output}{}",
                                new_errors
                                    .iter()
                                    .map(|e| e.text.as_str())
                                    .collect::<Vec<_>>()
                                    .join("\n")
                            ),
                        }
                    }
                }
                Err(e) => Outcome {
                    failed: true,
                    output: e,
                },
            }
        },
    );
}

/// The command's words. What `type` and `paste` type, and the value of
/// `fill [N] FIELD VALUE`, are taken as written, quotes included (formulas
/// have quotes of their own).
fn command_words(command: &str) -> Vec<String> {
    let (name, rest) = command.split_once(' ').unwrap_or((command, ""));
    let rest = rest.trim_start();
    match name {
        "type" | "paste" => vec![name.into(), rest.into()],
        "fill" => {
            let mut words = vec![name.to_string()];
            let mut rest = rest;
            // [N|all] FIELD, then the value.
            while let Some(word) = rest.split(' ').next().filter(|w| !w.is_empty()) {
                words.push(word.into());
                rest = rest[word.len()..].trim_start();
                if word.parse::<usize>().is_err() && word != "all" {
                    break;
                }
            }
            if !rest.is_empty() {
                words.push(rest.into());
            }
            words
        }
        _ => split_words(command),
    }
}

fn run(app: &mut App, dir: &Path, words: &[String]) -> Result<String, String> {
    let arg = |i: usize| -> Result<&str, String> {
        words
            .get(i)
            .map(String::as_str)
            .ok_or_else(|| format!("{}: missing argument {i}", words[0]))
    };
    match words.first().map(String::as_str).unwrap_or("") {
        "open" => {
            for name in &words[1..] {
                let path = dir.join(name);
                // A file already open is focused, as the app does.
                if let Some(id) = app.find_open(&path) {
                    app.active = Some(id);
                    continue;
                }
                // JSON is imported, as the app does: in the background, or
                // through the Import dialog if it has something to ask (as
                // CSV: `import`).
                let json = veta_core::convert::ImportFormat::from_path(&path)
                    == Some(veta_core::convert::ImportFormat::Json);
                if json && ImportDialog::new(path.clone()).asks() {
                    let _ = app.update(Message::FilesPicked(vec![path]));
                    continue;
                }
                let result = if json {
                    app.import_job(path.clone(), ImportSource::Json { casts: Vec::new() })
                        .run(&mut |_| true)
                        .map(|(doc, _)| Loaded::new(doc))
                } else {
                    Document::open(&path).map(Loaded::new)
                };
                let ok = result.is_ok();
                let _ = app.update(Message::Opened(path, result));
                if ok && !json {
                    finish_reading_into_memory(app);
                }
            }
            Ok(String::new())
        }
        "show" => {
            let range = match words.get(1) {
                Some(r) => Some(rows(r)?),
                None => None,
            };
            show(app, range)
        }
        "status" => Ok(status(app)),
        "steps" => {
            let (doc, tab) = (active_doc(app)?, active_tab(app)?);
            let mut out = String::new();
            for (i, op) in doc.steps().iter().enumerate() {
                // As the Steps pane names them.
                let name = crate::i18n::model::step_name_in(doc, i, op);
                let _ = writeln!(out, "{i}. {name}");
                let details = crate::panes::step_details(op);
                if let Some((lines, _)) = details.filter(|_| tab.expanded_steps.contains(&i)) {
                    lines.iter().for_each(|line| {
                        let _ = writeln!(out, "   {line}");
                    });
                }
            }
            Ok(out)
        }
        "select" => {
            let row = number(arg(1)?)?;
            let column = column(app, arg(2)?)?;
            grid(app, GridEvent::Select { row, column })
        }
        "rows" => {
            let range = rows(arg(1)?)?;
            grid(
                app,
                GridEvent::SelectRows {
                    row: range.start,
                    extend: false,
                },
            )?;
            grid(
                app,
                GridEvent::SelectRows {
                    row: range.end - 1,
                    extend: true,
                },
            )
        }
        "columns" => {
            let (first, last) = match arg(1)?.split_once('-') {
                Some((a, b)) => (column(app, a)?, column(app, b)?),
                None => {
                    let c = column(app, arg(1)?)?;
                    (c, c)
                }
            };
            grid(
                app,
                GridEvent::SelectColumns {
                    column: first,
                    extend: false,
                },
            )?;
            grid(
                app,
                GridEvent::SelectColumns {
                    column: last,
                    extend: true,
                },
            )
        }
        "type" => {
            let text = words[1..].join(" ");
            if app.edit.is_some() {
                let _ = app.update(Message::EditInput(text));
                Ok(String::new())
            } else {
                grid(
                    app,
                    GridEvent::StartEdit {
                        initial: Some(text),
                    },
                )
            }
        }
        "key" => key(app, arg(1)?),
        "click" => {
            let action = action(arg(1)?)?;
            // As with the mouse: a greyed-out button does nothing. (Actions
            // outside the ribbon, such as Undo by key, are always on.)
            if !app.ribbon_context(app.ui()).enabled(action) {
                return Err(format!("{action:?} is greyed out"));
            }
            let _ = app.update(Message::Action(action));
            Ok(String::new())
        }
        "fill" => fill(app, &words[1..]),
        "expand" => {
            let column = column(app, arg(1)?)?;
            grid(app, GridEvent::Expand { column })
        }
        "collapse" => {
            let column = column(app, arg(1)?)?;
            grid(app, GridEvent::Collapse { column })
        }
        "remove-step" => {
            let _ = app.update(Message::RemoveStep(number(arg(1)?)?));
            Ok(String::new())
        }
        "move-step" => {
            let (from, to) = (number(arg(1)?)?, number(arg(2)?)?);
            let _ = app.update(Message::MoveStep(from, to));
            Ok(String::new())
        }
        "edit-step" => {
            let _ = app.update(Message::EditStep(number(arg(1)?)?));
            Ok(String::new())
        }
        "preview-step" => {
            let id = app.active.ok_or("no file open")?;
            let level = match arg(1)? {
                "source" => 0,
                n => number(n)? + 1,
            };
            let _ = app.update(Message::PreviewStep(id, level));
            Ok(String::new())
        }
        "confirm" => {
            let _ = app.update(Message::ConfirmStep(arg(1)? == "yes"));
            Ok(String::new())
        }
        "save-recipe" | "load-recipe" => {
            let id = app.active.ok_or("no file open")?;
            let path = Some(dir.join(arg(1)?));
            let _ = app.update(if words[0] == "save-recipe" {
                Message::SaveRecipeTo(id, path)
            } else {
                Message::LoadRecipeFrom(id, path)
            });
            Ok(String::new())
        }
        // Answers the "replace the steps?" question of load-recipe.
        "recipe" => {
            let choice = match arg(1)? {
                "replace" => Some(true),
                "append" => Some(false),
                _ => None,
            };
            let _ = app.update(Message::RecipeChoice(choice));
            Ok(String::new())
        }
        "file-info" => file_info(&dir.join(arg(1)?)),
        // The selected cell's text, as the formula bar shows it.
        "cell" => {
            let id = app.active.ok_or("no file open")?;
            Ok(match app.cell_value(id) {
                Some(Some(text)) => format!("{text:?}"),
                Some(None) => "null".into(),
                None => "no cell selected".into(),
            })
        }
        "menu" => {
            // Right-click on the selection (or TARGET), then the item.
            let item = pick(&MENU_ITEMS, arg(1)?)?;
            let target = match words.get(2).map(String::as_str) {
                None | Some("cell") => MenuTarget::Cell,
                Some("item") => MenuTarget::Item,
                Some("entry") => MenuTarget::Entry,
                Some("field") => MenuTarget::Field,
                Some("rows") => MenuTarget::Rows,
                Some("blank") => MenuTarget::Blank,
                Some(name) => {
                    // As a right-click on the header: it selects the column
                    // first, unless it is already selected.
                    let c = column(app, name)?;
                    let selected = active_tab(app)?
                        .grid
                        .selected_display_columns()
                        .is_some_and(|r| r.contains(&c));
                    if !selected {
                        grid(
                            app,
                            GridEvent::SelectColumns {
                                column: c,
                                extend: false,
                            },
                        )?;
                    }
                    MenuTarget::Column(c)
                }
            };
            let id = app.active.ok_or("no file open")?;
            let position = iced::Point::ORIGIN;
            let _ = app.update(Message::Grid(
                id,
                GridEvent::ContextMenu {
                    target,
                    position,
                    by_key: false,
                },
            ));
            let _ = app.update(Message::Menu(item));
            Ok(String::new())
        }
        "cat" => std::fs::read_to_string(dir.join(arg(1)?)).map_err(|e| e.to_string()),
        "close" => {
            let id = app.active.ok_or("no file open")?;
            let _ = app.update(Message::CloseTab(id));
            Ok(match app.dialog {
                Some(Dialog::ConfirmClose { document }) => format!(
                    "asks: save the changes to {}?\n",
                    app.workbook
                        .get(document)
                        .map(|d| d.title_or(""))
                        .unwrap_or_default()
                ),
                _ => String::new(),
            })
        }
        "answer" => {
            let answer = match arg(1)? {
                "save" => CloseAnswer::Save,
                "discard" => CloseAnswer::Discard,
                "cancel" => CloseAnswer::Cancel,
                other => return Err(format!("answer: {other}?")),
            };
            let _ = app.update(Message::CloseAnswer(answer));
            // The save runs here, as its worker thread would.
            if let Some(id) = app.saving {
                let job = app
                    .workbook
                    .get(id)
                    .ok_or("no document")?
                    .save_job(None)
                    .map_err(|e| crate::i18n::errors::error_text(&e))?;
                let _ = app.update(Message::Saved(id, job.run(&mut |_| true).map(Slot::new)));
            }
            Ok(String::new())
        }
        "tabs" => Ok(app
            .tabs
            .iter()
            .filter_map(|t| {
                let doc = app.workbook.get(t.id)?;
                let mark = if app.active == Some(t.id) { ">" } else { " " };
                Some(format!("{mark} {}\n", doc_label(doc)))
            })
            .collect()),
        "same" => {
            let written = std::fs::read_to_string(dir.join(arg(1)?)).map_err(|e| e.to_string())?;
            let committed = scenario::root().join("files").join(arg(1)?);
            if std::env::var_os("VETA_BLESS").is_some() {
                std::fs::write(&committed, &written).map_err(|e| e.to_string())?;
            }
            let lines = |text: &str| -> Vec<String> {
                text.lines()
                    .filter(|l| !l.trim_start().starts_with("\"created_with\""))
                    .map(str::to_owned)
                    .collect()
            };
            let expected = std::fs::read_to_string(&committed).unwrap_or_default();
            match lines(&written) == lines(&expected) {
                true => Ok(format!("same as tests/scenarios/files/{}\n", arg(1)?)),
                false => Err(format!("differs from tests/scenarios/files/{}", arg(1)?)),
            }
        }
        "make-big" => {
            let rows = arg(2)?.parse().map_err(|_| "make-big: rows".to_string())?;
            veta_testkit::fixtures::big_sales(&dir.join(arg(1)?), rows);
            Ok(String::new())
        }
        "rm" => {
            for name in &words[1..] {
                std::fs::remove_file(dir.join(name)).map_err(|e| e.to_string())?;
            }
            Ok(String::new())
        }
        "memory" => {
            let bytes = veta_core::memory::parse_budget(arg(1)?).map_err(|e| e.to_string())?;
            veta_core::memory::set_budget(Some(bytes));
            Ok(String::new())
        }
        "source" => Ok(match active_doc(app)?.source_mode() {
            veta_core::source::SourceMode::InMemory => "in memory\n".into(),
            veta_core::source::SourceMode::Paged => "read as needed\n".into(),
        }),
        "paste" => {
            // What the clipboard holds, as typed: \t between cells, \n
            // between rows.
            let id = app.active.ok_or("no file open")?;
            let text = words[1..]
                .join(" ")
                .replace("\\t", "\t")
                .replace("\\n", "\n");
            app.paste(id, &text);
            Ok(String::new())
        }
        "cut" => {
            let id = app.active.ok_or("no file open")?;
            let _ = app.copy_selection(id, true);
            Ok(String::new())
        }
        "clear-filter" => {
            let _ = app.update(Message::ClearFilter);
            Ok(String::new())
        }
        "import" => {
            let path = dir.join(arg(1)?);
            let _ = app.update(Message::ImportPicked(Some(path)));
            Ok(String::new())
        }
        "ok" if matches!(app.dialog, Some(Dialog::Import(_))) => {
            let Some(Dialog::Import(dialog)) = &app.dialog else {
                unreachable!()
            };
            let (path, source) = (dialog.path.clone(), dialog.source());
            let _ = app.update(Message::Import(ImportMessage::Import));
            if app.opening.contains(&path) {
                // The worker's part, in place.
                let job = app.import_job(path.clone(), source);
                let result = job.run(&mut |_| true);
                let transfer = app.transfers.last().map(|t| t.id);
                let _ = app.update(Message::Imported(path, result.map(Slot::new)));
                if let Some(transfer) = transfer {
                    let _ = app.update(Message::TransferDone(transfer));
                }
            }
            Ok(String::new())
        }
        "ok" => {
            let message = match &app.dialog {
                Some(Dialog::Rows { .. }) => Message::Rows(RowsMessage::Apply),
                Some(Dialog::Writer { .. }) => Message::Writer(WriterMessage::Apply),
                Some(Dialog::Metadata { .. }) => Message::Metadata(MetadataMessage::Apply),
                Some(Dialog::Step { dialog, .. }) => {
                    let kind = format!("{dialog:?}");
                    Message::Step(match kind.split([' ', '(', '{']).next().unwrap_or("") {
                        "FilterDialog" => StepMessage::Filter(FilterMessage::Apply),
                        "SortDialog" => StepMessage::Sort(SortMessage::Apply),
                        "ReplaceDialog" => StepMessage::Replace(ReplaceMessage::Apply),
                        "CastDialog" => StepMessage::Cast(CastMessage::Apply),
                        "TypesDialog" => StepMessage::Types(TypesMessage::Apply),
                        "ColumnDialog" => StepMessage::Column(ColumnMessage::Submit),
                        "CustomDialog" => StepMessage::Custom(CustomMessage::Apply),
                        "FormatDialog" => StepMessage::Format(FormatMessage::Apply),
                        "SplitDialog" => StepMessage::Split(SplitMessage::Apply),
                        "CombineDialog" => StepMessage::Combine(CombineMessage::Apply),
                        "CollectDialog" => StepMessage::Collect(CollectMessage::Apply),
                        "MergeDialog" => StepMessage::Merge(MergeMessage::Apply),
                        other => return Err(format!("ok: not supported in {other}")),
                    })
                }
                _ => return Err("ok: no dialog open".into()),
            };
            let _ = app.update(message);
            Ok(String::new())
        }
        "save" => {
            let id = app.active.ok_or("no file open")?;
            let target = words.get(1).map(|f| dir.join(f));
            let job = app
                .workbook
                .get(id)
                .ok_or("no document")?
                .save_job(target)
                .map_err(|e| crate::i18n::errors::error_text(&e))?;
            app.saving = Some(id);
            let _ = app.update(Message::Saved(id, job.run(&mut |_| true).map(Slot::new)));
            Ok(String::new())
        }
        other => Err(format!("unknown command {other:?}")),
    }
}

/// Runs the work the app hands to other threads, as they would.
fn settle(app: &mut App) {
    for _ in 0..20 {
        if let Some(c) = &app.computing {
            let (id, target) = (c.document, c.target);
            finish_job(app, id, target);
        } else if app.stats.running.is_some() {
            finish_stats(app);
        } else {
            return;
        }
    }
}

fn active_doc(app: &App) -> Result<&Document, String> {
    app.active
        .and_then(|id| app.workbook.get(id))
        .ok_or_else(|| "no file open".to_string())
}

fn active_tab(app: &App) -> Result<&Tab, String> {
    let id = app.active.ok_or("no file open")?;
    app.tabs
        .iter()
        .find(|t| t.id == id)
        .ok_or_else(|| "no tab".to_string())
}

fn grid(app: &mut App, event: GridEvent) -> Result<String, String> {
    let id = app.active.ok_or("no file open")?;
    let _ = app.update(Message::Grid(id, event));
    Ok(String::new())
}

/// `fill [N] FIELD VALUE` for the types of a table's columns: in the Import
/// dialog and in that of the step.
fn types_field(field: &str, n: usize, value: String) -> Result<TypesMessage, String> {
    Ok(match field {
        // `fill N type T`: column N's type.
        "type" => TypesMessage::Type(n, pick(&CastTarget::ALL, &value)?),
        "decimal" => TypesMessage::Decimal(pick(&DecimalMark::ALL, &value)?),
        "date-format" => TypesMessage::DateFormat(value),
        "on-error" => TypesMessage::OnError(pick(&OnError::ALL, &value)?),
        _ => return Err(format!("fill: no field {field:?} in this dialog")),
    })
}

/// A row or step number (from 0).
fn number(text: &str) -> Result<usize, String> {
    match text.parse::<usize>() {
        Ok(n) => Ok(n),
        Err(_) => Err(format!("not a row number: {text}")),
    }
}

/// `5` or `2-7` (both included) as indices.
fn rows(text: &str) -> Result<std::ops::Range<usize>, String> {
    match text.split_once('-') {
        Some((a, b)) => Ok(number(a)?..number(b)? + 1),
        None => {
            let n = number(text)?;
            Ok(n..n + 1)
        }
    }
}

/// The screen column named `name` (fields joined with dots).
fn column(app: &App, name: &str) -> Result<usize, String> {
    let (columns, _) = active_tab(app)?.grid.layout();
    columns
        .iter()
        .position(|(n, _)| n == name)
        .ok_or_else(|| format!("no column {name:?} on screen"))
}

fn key(app: &mut App, name: &str) -> Result<String, String> {
    let nav = |nav| GridEvent::Navigate(nav);
    let editing = app.edit.is_some();
    // Keys for the open context menu.
    if app.menu.is_some() {
        let menu = match name {
            "Down" => Some(MenuKey::Next),
            "Up" => Some(MenuKey::Previous),
            "Home" => Some(MenuKey::First),
            "End" => Some(MenuKey::Last),
            "Enter" => Some(MenuKey::Choose),
            _ => None,
        };
        if let Some(key) = menu {
            return grid(app, GridEvent::Menu(key));
        }
    }
    let message = match name {
        "Shift+F10" => {
            let target = active_tab(app)?.grid.menu_target();
            let event = GridEvent::ContextMenu {
                target,
                position: iced::Point::ORIGIN,
                by_key: true,
            };
            return grid(app, event);
        }
        "Ctrl+Space" | "Shift+Space" => {
            let (row, _) = active_tab(app)?.grid.selected().ok_or("nothing selected")?;
            let extend = false;
            let columns = active_tab(app)?.grid.selected_display_columns();
            let column = columns.ok_or("nothing selected")?.start;
            let event = match name {
                "Ctrl+Space" => GridEvent::SelectColumns { column, extend },
                _ => GridEvent::SelectRows { row, extend },
            };
            return grid(app, event);
        }
        "Enter" if editing => Message::CommitEdit,
        "Enter" => {
            return grid(app, GridEvent::StartEdit { initial: None });
        }
        "Escape" => Message::Escape,
        "Delete" => {
            return grid(app, GridEvent::ClearCell);
        }
        "Up" if editing => return grid(app, GridEvent::EditMove(Nav::Up)),
        "Down" if editing => return grid(app, GridEvent::EditMove(Nav::Down)),
        "Tab" if editing => return grid(app, GridEvent::EditMove(Nav::Right)),
        "Up" => return grid(app, nav(Nav::Up)),
        "Down" => return grid(app, nav(Nav::Down)),
        "Left" => return grid(app, nav(Nav::Left)),
        "Right" => return grid(app, nav(Nav::Right)),
        "Home" => return grid(app, nav(Nav::RowStart)),
        "End" => return grid(app, nav(Nav::RowEnd)),
        "Ctrl+Home" => return grid(app, nav(Nav::Top)),
        "Ctrl+End" => return grid(app, nav(Nav::Bottom)),
        "PageDown" => return grid(app, nav(Nav::PageDown)),
        "PageUp" => return grid(app, nav(Nav::PageUp)),
        "Ctrl+-" => return grid(app, GridEvent::DeleteRows),
        "Ctrl++" => return grid(app, GridEvent::InsertRows),
        "Backspace" => {
            return grid(
                app,
                GridEvent::StartEdit {
                    initial: Some(String::new()),
                },
            );
        }
        "F2" => return grid(app, GridEvent::StartEdit { initial: None }),
        "Tab" => Message::Tab(false),
        "Shift+Tab" => Message::Tab(true),
        "F1" => Message::Key(Action::Shortcuts),
        other => {
            let combo = other
                .strip_prefix("Ctrl+")
                .ok_or_else(|| format!("unknown key {other:?}"))?;
            let (shift, letter) = match combo.strip_prefix("Shift+") {
                Some(l) => (true, l),
                None => (false, combo),
            };
            let action =
                Action::for_key(letter, shift).ok_or_else(|| format!("no shortcut {other:?}"))?;
            Message::Key(action)
        }
    };
    let _ = app.update(message);
    Ok(String::new())
}

/// `fill [N] FIELD [VALUE…]` in the open dialog.
fn fill(app: &mut App, words: &[String]) -> Result<String, String> {
    let (n, words, given) = match words.first().and_then(|w| w.parse::<usize>().ok()) {
        Some(n) if n > 0 => (n - 1, &words[1..], true),
        _ => (0, words, false),
    };
    // Writer settings: column N, `all` of them, or else the defaults for
    // new columns.
    let all = words.first().is_some_and(|w| w == "all")
        && matches!(app.dialog, Some(Dialog::Writer { .. }));
    let words = &words[usize::from(all)..];
    let line = match (all, given) {
        (true, _) => WriterLine::All,
        (_, true) => WriterLine::Column(n),
        _ => WriterLine::New,
    };
    let field = words.first().ok_or("fill: which field?")?.as_str();
    // `\s` for a space where spaces matter (they are trimmed otherwise).
    let value = words[1.min(words.len())..].join(" ").replace("\\s", " ");
    let flag = || match value.as_str() {
        "yes" | "true" => Ok(true),
        "no" | "false" => Ok(false),
        v => Err(format!("fill {field}: yes or no, not {v:?}")),
    };
    let message = match &app.dialog {
        Some(Dialog::Import(_)) => Message::Import(match field {
            "delimiter" => ImportMessage::Delimiter(pick(
                &[
                    Delimiter::Comma,
                    Delimiter::Semicolon,
                    Delimiter::Tab,
                    Delimiter::Pipe,
                    Delimiter::Other,
                ],
                &value,
            )?),
            "other" => ImportMessage::Other(value),
            "quote" => ImportMessage::Quote(pick(&Quote::ALL, &value)?),
            "header" => ImportMessage::Header(flag()?),
            _ => ImportMessage::Columns(types_field(field, n, value)?),
        }),
        Some(Dialog::Rows { .. }) => Message::Rows(match field {
            "count" => RowsMessage::Count(value),
            "place" => RowsMessage::Place(pick(
                &[RowPlace::Top, RowPlace::Bottom, RowPlace::At],
                &value,
            )?),
            "at" => RowsMessage::At(value),
            _ => return Err(format!("fill: no field {field:?} in the rows dialog")),
        }),
        // `fill scope N` (0: the file, N: column N), `fill N key K`,
        // `fill N value V`, `fill add`, `fill remove N`.
        Some(Dialog::Metadata { .. }) => Message::Metadata(match field {
            "scope" => {
                let i = value.parse().map_err(|_| "fill scope: a number")?;
                MetadataMessage::Scope(ScopeChoice(i, String::new()))
            }
            "key" => MetadataMessage::Key(n, value),
            "value" => MetadataMessage::Value(n, value),
            "add" => MetadataMessage::Add,
            "remove" => MetadataMessage::Remove(n),
            _ => return Err(format!("fill: no field {field:?} in the metadata dialog")),
        }),
        // `fill [N|all] FIELD VALUE`: column N's setting, every column's, or
        // the defaults for new columns (compression, dictionary, statistics).
        Some(Dialog::Writer { .. }) => Message::Writer(match field {
            "version" => {
                WriterMessage::Version(pick(&[FormatVersion::V1, FormatVersion::V2], &value)?)
            }
            "row-group" => WriterMessage::RowGroup(value),
            "compression" => WriterMessage::Compression(line, compression(&value)?),
            "encoding" => WriterMessage::Encoding(
                n,
                pick(
                    &[
                        Encoding::Plain,
                        Encoding::DeltaBinaryPacked,
                        Encoding::DeltaLengthByteArray,
                        Encoding::DeltaByteArray,
                        Encoding::ByteStreamSplit,
                        Encoding::Rle,
                    ],
                    &value,
                )?,
            ),
            "dictionary" => WriterMessage::Dictionary(line, flag()?),
            "statistics" => WriterMessage::Statistics(
                line,
                pick(
                    &[
                        StatisticsLevel::None,
                        StatisticsLevel::Chunk,
                        StatisticsLevel::Page,
                    ],
                    &value,
                )?,
            ),
            "bloom" => WriterMessage::Bloom(line, flag()?),
            _ => return Err(format!("fill: no field {field:?} in the writer dialog")),
        }),
        Some(Dialog::Step { dialog, .. }) => {
            let kind = format!("{dialog:?}");
            let kind = kind.split([' ', '(', '{']).next().unwrap_or("").to_string();
            let unknown = || format!("fill: no field {field:?} in {kind}");
            Message::Step(match kind.as_str() {
                "FilterDialog" => StepMessage::Filter(match field {
                    "column" => FilterMessage::Column(n, value),
                    "op" => FilterMessage::Op(n, pick(&FilterOp::ALL, &value)?),
                    "value" => FilterMessage::Value(n, value),
                    "case" => FilterMessage::CaseSensitive(n, flag()?),
                    "add" => FilterMessage::Add,
                    "remove" => FilterMessage::Remove(n),
                    "matching" => {
                        FilterMessage::Matching(pick(&[Matching::All, Matching::Any], &value)?)
                    }
                    _ => return Err(unknown()),
                }),
                "SortDialog" => StepMessage::Sort(match field {
                    "column" => SortMessage::Column(n, value),
                    "direction" => SortMessage::Direction(
                        n,
                        pick(&[Direction::Ascending, Direction::Descending], &value)?,
                    ),
                    "nulls" => SortMessage::Nulls(pick(&[Nulls::Last, Nulls::First], &value)?),
                    "add" => SortMessage::Add,
                    "remove" => SortMessage::Remove(n),
                    _ => return Err(unknown()),
                }),
                "ReplaceDialog" => StepMessage::Replace(match field {
                    "find" => ReplaceMessage::Find(value),
                    "with" => ReplaceMessage::With(value),
                    "find-null" => ReplaceMessage::FindNull(flag()?),
                    "with-null" => ReplaceMessage::WithNull(flag()?),
                    "whole-cell" => ReplaceMessage::WholeCell(flag()?),
                    "match-case" => ReplaceMessage::CaseSensitive(flag()?),
                    _ => return Err(unknown()),
                }),
                "TypesDialog" => StepMessage::Types(types_field(field, n, value)?),
                "CastDialog" => StepMessage::Cast(match field {
                    "type" => CastMessage::Type(pick(&CastTarget::ALL, &value)?),
                    "other" => CastMessage::Other(value),
                    "decimal" => CastMessage::Decimal(pick(&SEPARATORS, &value)?),
                    "thousands" => CastMessage::Thousands(pick(&SEPARATORS, &value)?),
                    "format" => CastMessage::Format(value),
                    "on-error" => CastMessage::OnError(pick(
                        &[OnError::Null, OnError::Fail, OnError::ErrorColumn],
                        &value,
                    )?),
                    _ => return Err(unknown()),
                }),
                "CustomDialog" => StepMessage::Custom(match field {
                    "name" => CustomMessage::Name(value),
                    "formula" => CustomMessage::Expression(value),
                    _ => return Err(unknown()),
                }),
                "ColumnDialog" => StepMessage::Column(match field {
                    "name" => ColumnMessage::Name(value),
                    // The column's type, or (`item-type`) its list's items.
                    "type" | "item-type" => {
                        let path = if field == "type" {
                            vec![]
                        } else {
                            vec![TypeStep::Item]
                        };
                        let option = match value.as_str() {
                            "List" => TypeOption::List,
                            "FixedList" => TypeOption::FixedList,
                            "Struct" => TypeOption::Struct,
                            "Map" => TypeOption::Map,
                            plain => TypeOption::Plain(pick(&TypeChoice::ALL, plain)?),
                        };
                        ColumnMessage::Type(path, option)
                    }
                    _ => return Err(unknown()),
                }),
                "FormatDialog" => StepMessage::Format(match field {
                    "op" => FormatMessage::Op(pick(&TextOp::ALL, &value)?),
                    _ => return Err(unknown()),
                }),
                "SplitDialog" => StepMessage::Split(match field {
                    "mode" => SplitMessage::Mode(pick(
                        &[SplitMode::Delimiter, SplitMode::Positions],
                        &value,
                    )?),
                    "keep" => SplitMessage::Keep(pick(&[SplitKeep::All, SplitKeep::One], &value)?),
                    "part" => SplitMessage::Part(value),
                    "delimiter" => SplitMessage::Delimiter(value),
                    "parts" => SplitMessage::Parts(value),
                    "positions" => SplitMessage::Positions(value),
                    _ => return Err(unknown()),
                }),
                "CombineDialog" => StepMessage::Combine(match field {
                    "name" => CombineMessage::Name(value),
                    _ => return Err(unknown()),
                }),
                // `fill N key yes|no`: column N is a key.
                "CollectDialog" => StepMessage::Collect(match field {
                    "key" => CollectMessage::ToggleKey(n, flag()?),
                    _ => return Err(unknown()),
                }),
                "MergeDialog" => StepMessage::Merge(match field {
                    "separator" => MergeMessage::Separator(value),
                    "name" => MergeMessage::Name(value),
                    _ => return Err(unknown()),
                }),
                other => return Err(format!("fill: not supported in {other}")),
            })
        }
        _ => return Err("fill: no dialog open".into()),
    };
    let _ = app.update(message);
    Ok(String::new())
}

const SEPARATORS: [Separator; 5] = [
    Separator::None,
    Separator::Dot,
    Separator::Comma,
    Separator::Space,
    Separator::Apostrophe,
];

/// A saved Parquet file's metadata and writer settings, as read back.
fn file_info(path: &Path) -> Result<String, String> {
    let df = veta_core::read_parquet(path, true).map_err(|e| e.to_string())?;
    let mut out = String::new();
    for kv in &df.metadata().key_value {
        if kv.key != "ARROW:schema" {
            let _ = writeln!(out, "{} = {}", kv.key, kv.value.as_deref().unwrap_or(""));
        }
    }
    let settings = df.writer_settings();
    let rows = df.file_info().map(|i| i.row_groups.len()).unwrap_or(0);
    let _ = writeln!(
        out,
        "format {:?}, {} row groups of up to {} rows",
        settings.format_version, rows, settings.max_row_group_rows
    );
    for field in df.schema().fields() {
        let c = settings.column(field.name());
        let _ = writeln!(
            out,
            "{}: {:?}, {:?}, dictionary {}, statistics {:?}, bloom {}",
            field.name(),
            c.compression,
            c.encoding,
            c.dictionary,
            c.statistics,
            c.bloom_filter
        );
        let mut metadata: Vec<_> = field.metadata().iter().collect();
        metadata.sort();
        for (key, value) in metadata {
            let _ = writeln!(out, "  {key} = {value}");
        }
    }
    Ok(out)
}

/// The right-click menu's items, for `menu`.
const MENU_ITEMS: [MenuItem; 39] = [
    MenuItem::AddColumn,
    MenuItem::AddField,
    MenuItem::AddFormulaColumn,
    MenuItem::AddInside,
    MenuItem::AddRow,
    MenuItem::ChangeType,
    MenuItem::ClearCell,
    MenuItem::Copy,
    MenuItem::Cut,
    MenuItem::DeleteItem,
    MenuItem::DeleteRows,
    MenuItem::DuplicateColumn,
    MenuItem::EditCell,
    MenuItem::EditKey,
    MenuItem::ExcludeValue,
    MenuItem::FillDown,
    MenuItem::FillUp,
    MenuItem::FilterColumn,
    MenuItem::FormatText,
    MenuItem::InsertColumnLeft,
    MenuItem::InsertColumnRight,
    MenuItem::InsertFormulaLeft,
    MenuItem::InsertFormulaRight,
    MenuItem::InsertItem,
    MenuItem::InsertItemBelow,
    MenuItem::InsertRowsAbove,
    MenuItem::InsertRowsBelow,
    MenuItem::KeepColumns,
    MenuItem::KeepRows,
    MenuItem::KeepValue,
    MenuItem::MoveColumnLeft,
    MenuItem::MoveColumnRight,
    MenuItem::Paste,
    MenuItem::RemoveColumns,
    MenuItem::RemoveField,
    MenuItem::RenameColumn,
    MenuItem::ReplaceValues,
    MenuItem::SortAscending,
    MenuItem::SortDescending,
];

/// A compression by name (`Zstd`, `Gzip`, …), at its default level.
fn compression(name: &str) -> Result<Compression, String> {
    Ok(match name {
        "Uncompressed" => Compression::Uncompressed,
        "Snappy" => Compression::Snappy,
        "Gzip" => Compression::Gzip(None),
        "Lzo" => Compression::Lzo,
        "Brotli" => Compression::Brotli(None),
        "Lz4" => Compression::Lz4,
        "Zstd" => Compression::Zstd(None),
        "Lz4Raw" => Compression::Lz4Raw,
        _ => return Err(format!("{name:?} is not a compression")),
    })
}

/// The item of `list` whose Debug name is `name`.
fn pick<T: std::fmt::Debug + Copy>(list: &[T], name: &str) -> Result<T, String> {
    list.iter()
        .copied()
        .find(|item| format!("{item:?}") == name)
        .ok_or_else(|| format!("{name:?} is not one of {list:?}"))
}

/// A ribbon action by its name (`SortAscending`).
fn action(name: &str) -> Result<Action, String> {
    use Action as A;
    const ALL: &[Action] = &[
        A::New,
        A::Open,
        A::Save,
        A::SaveAs,
        A::Close,
        A::Import,
        A::Export,
        A::LoadRecipe,
        A::SaveRecipe,
        A::Undo,
        A::Redo,
        A::Copy,
        A::Cut,
        A::Paste,
        A::KeepColumns,
        A::RemoveColumns,
        A::AddColumn,
        A::DuplicateColumn,
        A::RenameColumn,
        A::MoveColumnLeft,
        A::MoveColumnRight,
        A::FilterRows,
        A::KeepRows,
        A::RemoveRows,
        A::InsertRowsAt,
        A::SortAscending,
        A::SortDescending,
        A::CustomSort,
        A::ExpandStruct,
        A::CombineStruct,
        A::CollectList,
        A::ExpandAll,
        A::ExplodeList,
        A::DataType,
        A::ReplaceValues,
        A::FillDown,
        A::FillUp,
        A::SplitColumn,
        A::MergeColumns,
        A::FormatText,
        A::CustomColumn,
        A::IndexColumn,
        A::ToggleDetails,
        A::AppliedSteps,
        A::StatisticsPane,
        A::FileMetadata,
        A::WriterSettings,
        A::ZoomIn,
        A::ZoomOut,
        A::ZoomReset,
        A::Settings,
        A::Shortcuts,
        A::About,
    ];
    ALL.iter()
        .copied()
        .find(|a| format!("{a:?}") == name)
        .ok_or_else(|| format!("unknown action {name:?}"))
}

/// The active tab's table as text: a header of names and types, then the
/// rows with their numbers; `▸` marks the selected cell, `…` a cell not
/// read yet.
fn show(app: &App, range: Option<std::ops::Range<usize>>) -> Result<String, String> {
    let tab = active_tab(app)?;
    let (columns, num_rows) = tab.grid.layout();
    let first = tab.grid.first_row();
    let range = range.unwrap_or(first..(first + 15).min(num_rows));
    let selected = tab.grid.selected();
    let mut table: Vec<Vec<String>> = vec![
        std::iter::once("row".to_string())
            .chain(columns.iter().map(|(n, _)| n.clone()))
            .collect(),
        std::iter::once(String::new())
            .chain(columns.iter().map(|(_, t)| t.clone()))
            .collect(),
    ];
    for r in range.start..range.end.min(num_rows) {
        let mut line = vec![r.to_string()];
        for c in 0..columns.len() {
            let text = match tab.grid.value(r, c) {
                Some(Some(t)) => t.to_string(),
                Some(None) => "null".to_string(),
                None => "…".to_string(),
            };
            let mark = if selected.map(|(sr, _)| sr) == Some(r)
                && selected_screen_column(app, tab) == Some(c)
            {
                "▸"
            } else {
                ""
            };
            line.push(format!("{mark}{text}"));
        }
        table.push(line);
    }
    let widths: Vec<usize> = (0..table[0].len())
        .map(|c| {
            table
                .iter()
                .map(|l| l[c].chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    let mut out = String::new();
    for line in &table {
        let cells: Vec<String> = line
            .iter()
            .zip(&widths)
            .map(|(t, w)| format!("{t:<w$}"))
            .collect();
        let _ = writeln!(out, "{}", cells.join(" │ ").trim_end());
    }
    let _ = writeln!(out, "({} rows)", num_rows);
    Ok(out)
}

/// The selected cell's screen column.
fn selected_screen_column(app: &App, tab: &Tab) -> Option<usize> {
    let (targets, _) = tab.grid.selected_targets()?;
    let (source, path) = targets.first()?;
    let doc = app.workbook.get(tab.id)?;
    let schema = doc
        .schema_at(doc.evaluated_steps())
        .unwrap_or_else(|| doc.schema());
    let mut name = vec![schema.field(*source).name().clone()];
    name.extend(path.iter().cloned());
    let name = name.join(".");
    let (columns, _) = tab.grid.layout();
    columns.iter().position(|(n, _)| *n == name)
}

fn status(app: &App) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "title: {}", app.title());
    if let Ok(doc) = active_doc(app) {
        let _ = writeln!(
            out,
            "rows: {}, columns: {}",
            doc.num_rows(),
            doc.schema().fields().len()
        );
        // What the Steps pane marks: the step that stopped the others.
        if let crate::document::Status::Broken { step, error } = doc.status() {
            let error = crate::i18n::errors::error_text(&error);
            let _ = writeln!(out, "broken step {step}: {error}");
        }
    }
    if let Ok(tab) = active_tab(app)
        && let Some(filter) = tab.grid.filter()
    {
        let how = if filter.exclude { "hiding" } else { "showing" };
        let conditions = crate::i18n::model::conditions(filter);
        let _ = writeln!(out, "filter: {how} {conditions}");
    }
    if let Some(Dialog::Import(dialog)) = &app.dialog {
        // How the dialog will read the file, as it guessed or was told.
        let choices = dialog.columns().choices();
        let _ = match dialog.source() {
            ImportSource::Csv { options: o, .. } => writeln!(
                out,
                "import: delimiter {:?}, header {}, {choices}",
                o.delimiter as char, o.header,
            ),
            ImportSource::Json { .. } => writeln!(out, "import: {choices}"),
        };
    }
    if let Some(menu) = &app.menu {
        let sections = app.menu_sections(menu);
        let mut entries = sections.iter().flat_map(|(_, entries)| entries);
        let chosen = menu.chosen.and_then(|i| entries.nth(i));
        let label = chosen.map_or("", |(_, label, ..)| label);
        let _ = writeln!(out, "menu: {label}");
    }
    if let Some(dialog) = &app.dialog {
        let _ = writeln!(out, "dialog: {}", dialog.name());
        if let Dialog::ConfirmStep {
            document, breaks, ..
        } = dialog
        {
            let question = app.confirm_step_text(*document, breaks.as_deref());
            let _ = writeln!(out, "question: {question}");
        }
        // What Data Type and Replace Values start from and preview.
        if let Dialog::Step { dialog, .. } = dialog {
            if let Some(cast) = dialog.as_any().downcast_ref::<CastDialog>() {
                let _ = writeln!(out, "cast: {}", cast.choices());
                let _ = writeln!(out, "preview: {}", cast.summary());
            }
            if let Some(types) = dialog.as_any().downcast_ref::<TypesDialog>() {
                let _ = writeln!(out, "columns: {}", types.choices());
            }
            if let Some(replace) = dialog.as_any().downcast_ref::<ReplaceDialog>()
                && let Some(summary) = replace.summary()
            {
                let _ = writeln!(out, "preview: {summary}");
            }
            if let Some(split) = dialog.as_any().downcast_ref::<SplitDialog>() {
                let _ = writeln!(out, "preview: {}", split.preview());
            }
            if let Some(merge) = dialog.as_any().downcast_ref::<MergeDialog>() {
                let _ = writeln!(out, "preview: {}", merge.preview());
            }
        }
        // Step dialogs show their errors in a line of their own.
        let text = format!("{dialog:?}");
        if let Some(start) = text.find("error: Some(\"") {
            let rest = &text[start + 13..];
            let end = rest.find("\")").unwrap_or(rest.len());
            let error = rest[..end].replace("\\\"", "\"");
            let _ = writeln!(out, "dialog error: {error}");
        }
    }
    if let Some(edit) = &app.edit {
        let _ = writeln!(out, "editing: {:?}", edit.text);
        if let Some(error) = &edit.error {
            let _ = writeln!(out, "editor error: {error}");
        }
    }
    for banner in &app.errors {
        let kind = if banner.warning { "warning" } else { "error" };
        let _ = writeln!(out, "{kind}: {banner}");
    }
    if let Some(notice) = &app.notice {
        let _ = writeln!(out, "notice: {notice}");
    }
    out
}
