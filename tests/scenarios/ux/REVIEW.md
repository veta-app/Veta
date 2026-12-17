# UX review log

Each run of a UX scenario, what the screenshots showed, and the issues
opened. Newest first.

| Date | Scenario | Seen | Issues |
|---|---|---|---|
| 2026-12-17 | 002-sort-edit-stats | Load Recipe with no file: nothing happens (#301). Clicking a header selects the column (tinted); Sort Descending shows the step and a short "Computing…" card, gone in under 0.25 s on later runs (a delay before showing it would avoid the flash on tiny files; not filed). Double-click edits with the cursor after the old value (typing appends, as in spreadsheets); the editor text is left-aligned in a right-aligned number column. Enter moves down; Steps shows "Edited 1 cell" with an expander. Stats card readable; with an outlier the histogram and box plot squash to one bar. "Summary of all columns…" button looks disabled (dark grey). Ctrl+Z removes the step. | #301 |
| 2026-12-17 | 001-first-look | Start screen clear (New / Open, drop hint). Opened file: first cell selected, nulls in grey, types under names, status bar complete. Load Recipe is enabled with no file open (checked in 002). | — |
