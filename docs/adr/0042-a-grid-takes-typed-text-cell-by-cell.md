# A grid takes typed text cell by cell

On WindowsAgentArena, LibreOffice Calc was the one app where Trice passed under WAA's own step count but rarely under the strict one: 12 of 24 tasks against 3. The traces show why. The model wanted to fill a block in one call, typing `"Year\tCA changes\tFA changes\n"` into the sheet, and `type-into` refused: a table is not a field, and Calc's cells read as custom controls. So the model clicked a cell, typed one value, pressed Enter and looked again, cell after cell. `edit-spreadsheet` could not help either, because Calc held the file open.

Now `type-into` takes a grid of cells: a table, or a cell in one, directly or in a row. A field inside a table stays a field. Trice types the text as a person fills a sheet. A cell named is clicked first. A table types where its selection is, and gets the keyboard without a click, which would choose another cell. A tab moves one cell right, a line break presses Enter, and the last row is entered too, so that no cell is left being edited. Spreadsheets move to the next row under the first cell after a row typed with Tab, so a whole block is one call. The value of a cell is never set through the accessibility value of the grid, which would put the whole block into one cell.

## Considered options

- **Paste the block as tab-separated text.** One step, but Calc opens its Text Import dialog for pasted text with several lines, and other grids paste differently. Keys behave the same in Calc, Excel and Google Sheets.
- **A verb of its own for cells.** The contract already promised that `type-into` puts text into a cell, and the model reached for it; a second verb would split one intent across two names.
- **Set each cell's value through accessibility.** Calc does not expose its cells as fields, and a cell that takes a value would still need a step per cell.

## Consequences

A grid needs keys, so it needs the screen when Trice works in the background, as a field that takes keys only does (ADR 0039). An empty cell between two tabs is passed over, not cleared. Calc's AutoInput may complete a value typed into a column that already holds a longer one starting the same way; the check, which looks at the result, catches that like any other wrong value.
