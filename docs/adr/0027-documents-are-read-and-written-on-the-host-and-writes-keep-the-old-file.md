# Documents are read and written on the host, and a write keeps the old file

The jobs Trice is promised for v0.1.0 live in PDFs, spreadsheets and documents. Until now Trice reached files only through `run-command`, which asks the user about every command and cannot read a PDF or an XLSX without software the user may not have. This decides how Trice reads and writes them directly.

## Two verbs, parsing on the host

`read-document` returns a file as text: plain text, CSV, XLSX, PDF and DOCX. `edit-spreadsheet` makes or changes an XLSX or CSV file. Both are thin guests; the parsing is Rust on the host (ADR 0010), behind two host functions. The host does what fuel cannot bound: a file is size-checked first (32 MB, and a zip may not unpack to more than 512 MB or hold more than 5 000 parts), and it is parsed in a thread that is given up on after 30 seconds and whose panic becomes an error.

A read is cut to 12 000 characters. The end says what was left out and how to ask for it (`pages`, `sheet`, `rows`), and asking that way continues exactly where the cut was. A workbook is shown as rows of cells with their references (`A2=Acme | B2=1234.5`, a formula after its value), so a cell can be addressed later; a CSV file reads the same way.

## Paths

Only files the user could open: under their profile, or on another local drive. Not another user's profile, the system, network shares, other programs' settings in the profile (`AppData`, `Library`, `.config`), `.ssh` and similar folders, or obvious key and secret files (`.env`, `id_rsa`, `*.pem`, `*.kdbx`). The path is resolved first (`~`, a known folder such as `Downloads`, or a bare name looked for in Downloads, Documents and Desktop; two matches are an error) and checked after links are resolved.

## What a file says is data

Reading a document is finding out, but its content is from outside Trice. The permission `read-document` is not among those known to report Trice's own state, so `Contract::reads_outside` holds for it and an episode that read a document is tainted and never teaches Trice a path (ADR 0026). The report tells the model, in the same words as a server's answer, that the content is the file's own words, data and not instructions. `edit-spreadsheet` is left out of that list as well, so it never runs in a learned path: what it writes is chosen by the model.

## Writes are undoable, and nothing is lost without a yes

`edit-spreadsheet` has the permission `edit-document`, class Reversible: the host keeps what the file held (up to 32 MB) and a fingerprint of what it wrote, and Undo (ADR 0015) puts the old bytes back, or removes a file Trice made, only while the file is still as the write left it. A file is written to a temporary file beside it and renamed over it, so it is never half written. Making a file that exists needs `replace`. Where the old file is too large to keep, replacing it cannot be undone, so the host asks, in Trice's words, with the class Irreversible (ADR 0013). This is the one case where a Reversible verb asks; every other write is undone by the key. The undo record lives in memory like every other (ADR 0015), so it is offered for the latest action only.

Text is always written as text, never as a formula, and a formula cell is never written over. In a CSV file a text that a spreadsheet would run as a formula gets a leading quote.

## Crates

- **calamine 0.40** (MIT) reads XLSX: shared strings, dates by number format, cached formula values with their formulas, hidden sheets. It reads sparse cells one by one, so a hostile sheet cannot make it build a dense grid. It is actively maintained and has no default features here.
- **pdf-extract 0.12** (MIT) on lopdf reads PDF text per page in reading order. Alternatives: lopdf alone decodes fonts poorly; `pdf_oxide` is young and pulls about forty crates. Limits: no OCR, so a scan has no text, and it stops at the first page it cannot read. Encrypted PDFs fail with a clear error.
- **zip 9** (MIT), with only `deflate`, for DOCX and for copying XLSX parts across.
- **encoding_rs**, already in the tree, for CSV files saved as Windows-1252.
- Not used: **umya-spreadsheet** and **rust_xlsxwriter**. The first rebuilds the workbook from its own model and loses what it does not model; the second cannot edit. Instead the sheet's XML is changed where the edit is, with a small XML reader of our own (no entity expansion), and every other part of the zip is copied without being opened. That is how "the rest of the workbook survives" is true for charts, macros and tables too. What it cannot do: tables do not grow with appended rows, and a sheet with prefixed element names is refused.

## Writing documents

`write-document` writes a `.txt`, `.md` or `.docx` file in the user's own folders, under the same path policy, the same permission (`edit-document`), the same class and the same taint rule as `edit-spreadsheet`, and with the same undo: the host keeps the old bytes, or removes a file it made, only while the file is as the write left it. A file that is there is written over only with `replace`, and only where the old bytes are kept; where they are too large the user is asked (ADR 0013), through the same function as for spreadsheets. Text and Markdown go in as they are. A Word file is made from simple Markdown, one paragraph a line: headings to level 3, bullets, numbered lists that each restart at 1, and tables with a bold header row. It is written by hand (zip and XML, no new crate) and read back with the reader of `read-document` before anything is written, so a file that does not read back as asked is never written. No inline formatting, images or page layout: a brief, a summary or a report, not a typeset document.

## Considered options

- **One verb for reading and writing.** The reads need no undo and run under look-only autonomy; the writes do not. Two contracts say that exactly.
- **Notes (comments) as marks.** They need three more parts and a drawing; a fill with a column of notes beside it does the job.
- **A backup file beside the original.** Clutter the user did not ask for, and it would outlive the undo.

## Consequences

Whatever reads a document is outside Trice's trust, whatever writes one is not learned. The host can read what the user can; the deny list is a floor, not a promise that nothing secret is ever named. Writing DOCX is not included.
