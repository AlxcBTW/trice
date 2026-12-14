# A change works out again every formula that reads it

ADR 0045 left one gap. When Trice changes a cell that a formula reads, the formula keeps the value it came to before the change. ADR 0045 assumed the app would set it right on open. It often does not. LibreOffice trusts the saved values of a file that Excel or LibreOffice saved, and by default it never works an Excel file out again on load. It does not read `fullCalcOnLoad` either. Excel works out again only what it knows changed, and it does not know about a change made outside it. File viewers, pandas and Trice's own `read-document` show only the saved value. A total that is wrong looks just like one that is right.

## What Trice does

After the edits of one `edit-spreadsheet` call are applied, Trice finds every formula in the workbook that reads a changed cell, directly or through other formulas, on any sheet. It works them out again in order, so each formula reads values that are already right.

- **A formula in ADR 0045's grammar** gets its new value, whoever wrote it, Excel or Trice. A shared formula counts, moved to its cell as a fill moves it.
- **Any other formula** (`IF`, `VLOOKUP`, another sheet, a name) loses its saved value. The workbook is marked `fullCalcOnLoad`, so Excel works everything out when it opens the file. LibreOffice works out a formula that has no saved value. A reader that shows only saved values shows nothing there, which is plainly unfinished rather than quietly wrong.
- **A formula whose reach Trice cannot bound** counts as reading every changed cell: a defined name, `INDIRECT`, `OFFSET`, a table, a range over several sheets, a spilled range, another file, or a cycle.

The edit says which formulas were worked out again and to what, and which ones were cleared.

## Considered options

- **Mark the workbook `fullCalcOnLoad` and nothing more.** Only Excel honours that. LibreOffice and every reader of saved values would still show the old totals.
- **Clear every formula's value after any change.** It is always safe, but a sheet full of `VLOOKUP`s would show nothing anywhere after a change to one unrelated cell.
- **Work out every function Excel has.** That needs a spreadsheet engine. ADR 0045's grammar already covers the totals Trice writes and most of the totals people write. Anything beyond it is better done by the app than guessed at.

## Consequences

Working out what a formula reads costs time in a very large workbook. Past 20 million checks, Trice stops looking: it clears every formula that might be affected and leaves the work to the app. A formula outside the grammar that reads a changed cell shows no value until the file is opened in its app.
