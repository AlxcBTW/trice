# A drag is a verb of its own, and the button always comes up

Trice could click but not drag, so it could not draw on a canvas, select text with the mouse, move a slider, resize something or drag a file. In the WindowsAgentArena task "Open Paint and draw a red circle" it picked red and the Oval tool and then had no way to put the shape on the canvas. Drawing is one example of a general gap: anything the accessibility interface does not expose as a control is reached by pointing in a picture (ADR 0021), and pointing includes moving with a button held.

## Decision

**`drag` is a new verb, next to `click-at`, not an option of it.** It takes a start point, one to 199 further points, a button (left unless said), an optional key to hold (Shift, Ctrl or Alt) and the model's words for what is dragged. Points are in the pixels of the latest picture, mapped to the screen exactly as `click-at` maps them, and the same checks run before and after the window is brought to the front: the window must not have moved since the picture.

**A path, not two points.** A circle is drawn as a polygon, a freehand line as many points. A path is at most 200 points, the start included: enough for a smooth curve, and short enough that the user can judge it from the words below.

**Small steps, short pauses.** Trice moves between the points in steps of at most 6 pixels (more on a path so long that it would take over 1 500 moves), rests 4 ms between moves and 40 ms after the press and before the release. Apps that sample the pointer, as drawing apps do, then see one continuous stroke, and a drag threshold is crossed in the first step.

**The button always comes up.** A press that fails halfway, a move that is refused, or a key that cannot be held ends the same way: the button is released and the held key let up before the call returns, and every failure is reported, the first as it came and then any release or key-up that failed, so that the caller learns when a button may still be down. The drag runs against a small seam, a pointer that can move, press, release and hold a key. Windows moves a real one with `SendInput`, absolute on the virtual desktop; macOS posts the system's own dragged events (left, right or other mouse dragged) with the key pressed as a real key event and carried as a flag on each mouse event, and lifted again on every path; the tests move one that only remembers, which is how "released whatever fails" is tested without a desktop. The cursor goes back to where it was afterwards, as for a click.

**Consent matches `click-at`, in Trice's words.** It is an effect of unknown reach, so it asks under every autonomy, at the effect, and runs in a plan at once as `click-at` does (ADR 0029). The question quotes the model's word: "Drag “the red circle” in Paint?" The consequence is Trice's own and tells the route by place in the picture, not by number: "Trice presses the left mouse button at the upper left of a picture of Paint, moves it along a path of 24 points to the lower right, and lets go. It cannot tell what that does: it may draw, select, move, resize or delete something." The action class is irreversible, like a click from a picture.

## Considered options

- **An option of `click-at` (a list of points, click when there is one).** One verb with two shapes: the schema grows a list that is usually one point, the consent question says "Click" for something that is not a click, and a model that wants a click can no longer be told in one sentence what the verb does. A verb whose contract is one sentence is easier to choose, and its question can say what will happen. The cost is one more verb in the list the model reads; its description is long because the path is the part models get wrong.
- **Drag between two numbered controls.** Exact, and worth adding if drag-and-drop between controls becomes common, but it cannot draw, select text or move a slider, which is the gap here.
- **Press, move and release as three verbs.** The model could leave the button down between calls, and a run that ends there leaves it stuck on the user's own PC. One call that always releases cannot.
- **Move with `SetCursorPos` only.** It moves the cursor but does not send moves as input with a button held, and apps that sample moves miss the stroke.

## Consequences

Drawing and selecting by mouse are possible wherever a picture can be taken; the first thing to look for in a failed drag is whether the app took the stroke as one, and the model sees again after each drag since the check reads what changed. A long stroke takes seconds, during which the user's own mouse is not theirs. On macOS a drag needs a picture first, which needs macOS 14 and the Screen Recording permission (ADR 0021). The drag runs on the thread of the call and cannot be stopped from outside once it began; it holds no lock of the latest picture meanwhile, and the button and key come up when a move fails. On Windows, `SendInput` only queues an event, and input to a window of a higher integrity level (an app run as administrator) is dropped without an error, so after the stroke Trice compares the pointer with the last point and reports plainly when it did not end there.
