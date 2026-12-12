# Consent is asked at the effect, in Trice's words

Some verbs do what cannot be undone, such as emptying the trash, or what other people will see. The gate of their action class (ADR 0010) says the user has to consent first. This decides where Trice asks, with whose words, and how the answer comes back.

Trice asks inside the host function that has the effect, at the moment it would happen, never before the verb runs. The question is written by Trice from what the system reports, with numbers where there are any: "Empty the Recycle Bin? 23 items (1.2 GB) will be deleted for good." Neither the model nor the verb words it, so neither can play down what happens. The button that gives consent repeats the act ("Empty Recycle Bin"); Cancel has the keyboard first, so an Enter meant for the question never says yes; Escape, a new question or closing the panel say no. Each question carries a number its answer must carry back, so a late answer never reaches a later question.

The question shows in the panel the user asked from. The thread that runs the verb waits for the answer; a no comes back to the model as the verb's error ("The user chose not to empty the Recycle Bin, so nothing was deleted.") and the model answers with it. A permission names how far its effect reaches, and a verb's class is exactly that of its gravest permission: a verb cannot pass for Reversible while it can empty the trash, nor claim to be Irreversible when nothing it may do asks the user first.

## Considered options

- **Ask before the verb runs, from its contract or the model's call.** Simple, but the words would come from the verb or the model, and they would describe an intent, not what is actually there: "Empty the trash?" says nothing about the 1.2 GB in it.
- **Let the system ask, as Explorer and Finder do.** It would be in the system's words, but in a second dialog outside the Island, with its own focus rules, and not every effect has one.
- **Refuse what needs consent and tell the user to do it themselves.** What Trice did until now. Safe, but it leaves the user with the work.

## Consequences

- Every host function with an effect beyond Reversible must ask before it acts, and is reviewed for its wording.
- A verb run outside the panel, such as by the doctor, has no one to ask, so such an effect never happens there.
- Effects that are Shared, such as sending mail from an account, will ask the same way, showing what goes out and to whom.
