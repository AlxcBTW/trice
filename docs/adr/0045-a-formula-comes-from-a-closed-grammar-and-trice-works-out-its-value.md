# A formula comes from a closed grammar, and Trice works out its value

ADR 0027 made `edit-spreadsheet` write text as text, never as a formula, so nothing read from a web page or a mail could become one. That left out what people ask a spreadsheet for most: a total under a column, an average, a share of a total. Asked for "the sum at the bottom", the model wrote the rows and then tried to type the formula through Excel's automation with a shell command. That needs the user's yes, an app with a licence, and a window Trice does not see.

Now `edit-spreadsheet` has a `formula` op: `{op:"formula", cell:"D12", formula:"=SUM(D2:D11)"}`. With a range as `cell`, such as `E2:E11`, the formula is filled down or across as a spreadsheet fills it: `=C2*D2` becomes `=C3*D3`, and a `$` keeps a row or column.

## What a formula may hold

Numbers, cells such as `D2` or `$D$2`, ranges such as `D2:D11` inside a function, `+ - * /`, brackets, and six functions: `SUM`, `AVERAGE`, `MIN`, `MAX`, `COUNT` and `ROUND`. The formula is parsed into that grammar and written again from what was parsed. The model's text never goes into the file as it is, so it cannot hold text, another sheet, another file, a link (`HYPERLINK`), a call out (`WEBSERVICE`, DDE) or a name. ADR 0027's rule holds as before: text is never a formula, and a formula cell is never written over.

## Trice works out the value

A formula cell keeps the value it last came to beside the formula, and many readers show only that: LibreOffice by default for a file Excel did not save, file viewers, pandas, and Trice's own `read-document`. A formula with no value would read as empty until someone opened and saved the file in Excel. So Trice works out each formula as a spreadsheet does and writes both. In a range, text, yes-or-no and empty cells are skipped; in arithmetic, an empty cell is 0 and text is refused. `ROUND` rounds halves away from zero at the fifteen digits a spreadsheet keeps. A formula that would come to an error is not written, and the edit says why: it divides by zero, it refers to its own cell, or it reads a cell with text, an error, or a formula whose value the file does not keep. The edit is read back, value and formula, before anything is written.

A CSV file keeps no formulas, so there the cell gets the value, and the edit says so. A field that looks like a number written another way, such as `1.234,56`, is refused rather than left out of a total without a word.

## Considered options

- **Write the formula and let the app work it out** (`fullCalcOnLoad`, as XlsxWriter and openpyxl do). LibreOffice does not do that by default, and readers that only read values see nothing or 0.
- **Write the number and no formula.** The total would not follow a changed row, and the user asked for a sum, not a number.
- **Let any formula through.** One formula from outside can fetch a page or start a program when the file is opened. A closed grammar is the only way to keep ADR 0027's promise.

## Consequences

The functions are a short list on purpose. `IF`, `VLOOKUP`, percentages and dates are still done in the app. When Trice later changes a cell that a formula reads, that formula's saved value is not worked out again. It never was, and an app that works formulas out when it opens the file sets it right.
