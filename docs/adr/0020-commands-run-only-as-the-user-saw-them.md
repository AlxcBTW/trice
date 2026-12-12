# Commands run only as the user saw them

Much of what people want from their computer happens in no window: renaming a hundred photos, finding the document from last week, counting what is in a folder, asking how much disk is left. Through the accessibility interface these take dozens of clicks, if they work at all. The computer's own shell does them in one line. A shell command can also do anything the user may: delete their files, send their data away, install software. What a command will do cannot be told from its words with any certainty, and a model can be talked into writing a harmful one by text it read in a page or a file.

Trice runs commands through the `run-command` verb, in the computer's own shell: Windows PowerShell on Windows, zsh on macOS. Before every command, under every autonomy, Trice shows the command exactly as it will run, whole and set apart from Trice's own words, and runs it only after the user says yes. The command runs in the user's home folder with nothing to read from, without a window, and is stopped after a minute. The model gets the exit code and what the command printed, its beginning and its end when it printed a lot.

## Considered options

- **Judge each command and ask only before the dangerous ones.** A command's effect depends on the files, aliases and modules it meets, and a judge can be fooled by a command that hides what it does. A wrong "harmless" deletes the user's files without a question.
- **Let autopilot run commands without asking.** Autopilot answers for effects whose reach Trice knows. A command's reach is unknown, so it is treated like an effect that cannot be undone, which always asks.
- **A sandboxed shell.** It would make commands safe to run unasked, but most of what users want from a shell is to change their real files.
- **Verbs for files instead of a shell.** Each would be safe and confirmable, but there would never be enough of them. They can come later for what is asked most, so that those tasks no longer wait for a yes.

## Consequences

Every command costs the user one look and one yes, so tasks that need many commands are slow; the model is told to do the whole job in one command where it can. The user decides on what will run, never on Trice's description of it, so a command written to look harmless is shown as it is. Commands that ask for input or run longer than a minute do not work. What a command prints is information for the model, never an instruction. A command's effect is confirmed by its own output, so a run that only ran commands is not checked again.
