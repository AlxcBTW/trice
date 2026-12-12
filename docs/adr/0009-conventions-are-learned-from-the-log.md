# Learn conventions from the log every time, and store none

ADR 0002 says a convention stays only while replay shows it saves effort, and expires. We could keep a convention library on disk and update it. We do not: Trice learns the conventions from the log whenever the log gains a reaction, and at start.

The first conventions come from dictation. Where the user corrected a short stretch of what was said (at most three words, as in a name the recogniser spells wrong), that correction is a candidate. Replay applies each candidate to every recent dictation whose reaction is known and compares the result with what the user kept. A candidate passes when it makes no episode worse and helps in at least two. It holds in every app when that saves at least as much as holding in each app where it passes, and otherwise only in those apps. At most 64 are kept, strongest first. Only the last 90 days count as evidence, so a convention expires when its evidence ages out.

Learning from scratch keeps the log the only record, so nothing can drift from it, and deleting the log forgets everything. A convention that misfires shows up as an edit, and the next learning drops it, because replay then sees an episode it made worse. The cost is the time to learn: 16 ms for 5 000 episodes on a laptop. That is small enough to repeat after every reaction.
