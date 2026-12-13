# A command is checked, and a failed command is not done

ADR 0019 runs the check only after a click, typed text or keys, because other verbs read their result back themselves. `run-command` does not. Its report is what the command printed and its exit code, which say that the command ended, not that it did what was asked. On WindowsAgentArena, runs that only ran a command ended with "done" while the files they made had full paths where the request asked for names, or carried an option no one asked for. Nothing looked. Worse, a command that ended with an error still counted as done: `run-command` returned its report as a success for any exit code, so the action was recorded as done and the run as finished.

Now a verb is checked when its report is not a read-back of its effect: when it clicks, types or presses keys, as before, or when it runs a command. `run-command` says in its contract what done means: what the request names exists exactly as asked, judged by looking at it afterwards and not from what the command printed (ADR 0036). A command that ends with an exit code other than 0, or is stopped for running too long, is an error. The model reads the same report as before, now as an error, and the action is not done.

To let the check look at what a command did to files without running a command itself, `read-document` also reads a folder: its folders, then its files with their size and when they last changed. It reaches only what it already reaches for files, and leaves out what may hold keys or settings.

## Considered options

- **Check every task.** Opening a folder or setting the volume is confirmed by the verb, so a check there still costs seconds for nothing (ADR 0019 stands for those verbs).
- **Judge success by the exit code alone.** Some tools use other codes for success, such as robocopy, and a command can succeed and still do the wrong thing. The code makes a failure an error; the check judges the result.
- **A list of commands that need no check.** This would be a list of special cases that grows with every tool. The check is one rule for all of them.

## Consequences

A run that ran a command takes a few seconds longer and costs one more conversation. A command whose tool uses a non-zero code for success reads as an error; the model sees its full output and may go on, and the check judges what is there. The user's own reaction stays the final word, as before.
