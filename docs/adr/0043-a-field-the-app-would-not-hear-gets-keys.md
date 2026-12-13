# A field the app would not hear gets keys

On WindowsAgentArena, Trice renamed a sheet in LibreOffice Calc by setting the Rename Sheet dialog's Name field to "LARS Resources" and clicking OK. The field showed the new name and the dialog closed, but the sheet kept its old name. The model opened the dialog again, found "Sheet1" in it, and typed the name key by key, after which the tab read "LARS Resources". The Format Cells dialog's Format Code field went the same way.

LibreOffice on Windows speaks MSAA and IAccessible2, not UI Automation, so UI Automation reaches it through its MSAA proxy. A value set through the proxy becomes the field's text, which reads back as set, but LibreOffice does not hear of it as an edit, and its dialog takes the value it last heard of.

Now a field whose provider is the MSAA proxy gets the keyboard where Trice may type, and Trice types the text as keys after selecting what the field held, as it already does for rich editors that keep their old content. Where Trice works in the background and may not type, it still sets the value, as before: a value that may not be heard is better than a step that cannot run. Plain Win32 fields have a proxy of their own, which the app hears, and keep taking a whole value.

## Considered options

- **Keys for every field.** It is how a person types, and every app hears it, but it needs the screen and the keyboard for every field, so Trice could no longer fill a form in the background.
- **Keys for LibreOffice only, by its name.** It fixes the case seen, but the cause is the proxy, and other apps that speak only MSAA, such as Firefox's web pages, are reached the same way.
- **Set the value, then type one key and delete it, so the app hears an edit.** Fields that format their value, such as a number with a unit, may rewrite it on that key, and the step would still depend on how each app handles one keystroke.

## Consequences

Typing into an MSAA-proxied field brings its window to the front and takes a moment longer. The `libreoffice` CI job installs LibreOffice and checks that Calc's Name Box gets keys where Trice may type and a whole value where it may not.
