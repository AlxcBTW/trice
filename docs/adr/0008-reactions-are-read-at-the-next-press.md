# Read a reaction at the next press, from the field the text went into

Learning needs to know what the user did with an outcome: kept it, changed it or removed it. Edits are the strongest signal, since they show what the user wanted said. ADR 0003 rules out watching for them as they happen.

So Trice reads them late. When a gesture inserts text, Trice remembers the field it went into and the text. When the user next presses the key in that same field, Trice reads the field's text once, as part of that gesture, and judges the earlier episode (`trice_core::judge`):

- **Accepted:** the text is still there.
- **Edited:** at most half of its words changed, and the stretch of the field it became is kept as the edit.
- **Undone:** it is gone.

The reaction is appended to the log as its own record that names the earlier episode, so the log stays append-only.

A reaction stays unknown when the user never returns to that field, which is the price of not watching. We prefer it to the alternatives. Watching the field until it loses focus would break ADR 0003. Asking the user to rate outcomes is effort the product exists to remove. Reading the field uses UI Automation on Windows and the Accessibility API on macOS, only at a press, only in the field Trice wrote to, and never in a password field.
