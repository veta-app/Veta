//! The table: its events (selecting, editing, menus, moving columns) and
//! the rows it reads.

use super::*;

impl App {
    /// Grid events and rows read for it.
    pub(crate) fn grid_message(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::RowsRead(id, read, result) => {
                self.grid_do(id, |grid, doc| grid.install_read(read, result, doc));
            }
            Message::Grid(id, event)
                if !self.editable(id)
                    && matches!(
                        event,
                        GridEvent::StartEdit { .. }
                            | GridEvent::ClearCell
                            | GridEvent::InsertRows
                            | GridEvent::DeleteRows
                            | GridEvent::MoveColumn { .. }
                    ) =>
            {
                // Typing in an earlier step's rows or a filter's just does
                // nothing; a broken step says what to do (#326).
                let broken = self
                    .workbook
                    .get(id)
                    .is_some_and(|d| matches!(d.status(), Status::Broken { .. }));
                if broken || !matches!(event, GridEvent::StartEdit { .. }) {
                    self.not_editable(id);
                }
            }
            Message::Grid(id, event) => match event {
                GridEvent::Zoom(steps) => self.zoom_by(steps),
                GridEvent::StartEdit { initial } => return self.start_edit(id, initial),
                GridEvent::EditMove(nav) => {
                    if self.commit_edit() {
                        self.grid_do(id, |grid, doc| grid.apply(GridEvent::Navigate(nav), doc));
                        return iced::widget::operation::focus(GRID_ID);
                    }
                }
                GridEvent::InsertRows | GridEvent::DeleteRows
                    if let Some(item) = self.selected_cell_item(id) =>
                {
                    let change = if event == GridEvent::InsertRows {
                        ItemChange::InsertAbove
                    } else {
                        ItemChange::Remove
                    };
                    return self.insert_or_remove_item(id, &item, change);
                }
                GridEvent::InsertRows => self.insert_rows(id, false),
                GridEvent::MoveColumn { from, to } => self.move_column(id, from, to),
                GridEvent::DeleteRows => self.delete_rows(id),
                GridEvent::Menu(key) => return self.menu_key(key),
                GridEvent::ContextMenu {
                    target,
                    position,
                    by_key,
                } => {
                    self.commit_edit();
                    self.menu = Some(ContextMenu {
                        document: id,
                        target,
                        position,
                        // By key, Enter does the first entry at once.
                        chosen: by_key.then_some(0),
                    });
                    // Drawn over the window, the menu takes the keyboard from
                    // the table, which passes it its keys.
                    return iced::widget::operation::focus(GRID_ID);
                }
                GridEvent::ClearCell => self.clear_selection(id),
                event => {
                    if matches!(
                        event,
                        GridEvent::Select { .. }
                            | GridEvent::SelectItem { .. }
                            | GridEvent::SelectRows { .. }
                            | GridEvent::Navigate(_)
                    ) {
                        self.commit_edit_or_drop();
                    }
                    self.grid_do(id, |grid, doc| grid.apply(event, doc));
                }
            },
            _ => unreachable!("not a table message"),
        }
        Task::none()
    }
}
