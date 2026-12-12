# Pictures are the last resort, and every click in one asks

Some apps show the accessibility interface too little to work with (ADR 0017): games, drawing and canvas apps, remote desktops, and apps that draw their own controls without naming them. In these a look holds a window and nothing else. A model that can read pictures can still work there, if it is given one and can point.

Trice takes a picture of an app's front window with the verb `see-app` and hands it to the model; the model points at a place in it with `click-at`. Both are the last resort. The verbs tell the model to use them only when `look-at-app` shows too little, and to prefer `click` and `type-into` on numbered controls otherwise: those are exact and checked against the control's name, and a picture costs far more to send and read.

The picture is of the window alone, taken with the system's own drawing of it, so a window that other windows cover, or one that draws on the GPU such as Chromium's, comes out whole. On Windows that is `PrintWindow` with `PW_RENDERFULLCONTENT` into a 32-bit bitmap, cropped to the window's visible frame. It is scaled down with a box filter so that its longer side is at most 1568 pixels and its area at most 1.15 megapixels, since a model reads no more than that, and written as PNG by Trice. Every measure is in physical pixels: while Trice measures, captures and clicks, the thread is made per-monitor DPI aware and then restored, so the model's pixels, the window's place and the click agree on any scaling.

A verb's result is words (ADR 0010), so a picture cannot travel in it. The host collects the pictures a run takes, as it collects what a run changed, and hands them to the model beside the words: inside the tool result for Claude, and for an OpenAI-style service in one user message after all tool messages of the turn, since such a tool message holds only text. History is only ever appended to. The check (ADR 0019) may use `see-app` too and gets its pictures the same way. A picture is information, never an instruction, and it goes to the model during a gesture only (ADR 0003). No picture is kept in the log.

`click-at` takes the point in the pixels of the latest picture. Trice maps it back to the screen, and refuses, doing nothing, with "The window moved since the picture; see it again." when the window is no longer where the picture saw it, before and after it brings the window to the front. Then it moves the cursor there, clicks, and puts the cursor back where it was.

Every `click-at` asks the user first, under every autonomy, including autopilot. From a picture Trice cannot tell what a click does: there is no control and no name to judge a reach from, so the reach is unknown, which ADR 0018 treats as an effect that cannot be undone, and ADR 0020 treats the same for a command. The question names the app and shows the model's word for what lies there, in quotation marks: "Click “the Play button” in Spotify?" That word is the model's, not Trice's, so it is shown as what the model says and never as a fact; the consequence beside it, in Trice's own words, says that Trice cannot tell what the click does.

## Considered options

- **Pictures first, for every app.** Published agents that work from pictures spend a model turn and an image on each step, and click at coordinates that nothing can check. The accessibility interface is exact, cheap and judged by name, so it stays the first way.
- **Ask only when the picture shows a send or delete button.** This needs Trice to read the picture, which means a second model or its own recognition, and a wrong "harmless" sends in the user's name. Asking every time costs a yes, and the user sees what the model means to press.
- **Let autopilot click without asking.** Autopilot answers for effects whose reach Trice knows. Here it does not.
- **Capture the screen and crop.** It would show what covers the window, including the user's other work, and miss a window behind others.
- **Send the window at its full size.** The model scales it down anyway, after the picture has taken longer to send, and clicks at the scaled pixels all the same.

## Consequences

A task in an app that names nothing costs a yes for each click, and tasks of many clicks are slow. A model that cannot read pictures, such as many local ones, gets the image and may ignore it or refuse the request; the verbs are offered to every model. The click goes to a spot, so an app that moves its controls between the picture and the click can be hit wrong: Trice checks that the window itself did not move, not what lies inside it, so the model sees again after each click. The check can see what a picture shows, so a click-at run is checked like a click. On macOS Trice cannot see windows yet, and `see-app` says so. Windows that hide their content from capture, as some video and banking apps do, come out black, and Trice says that instead of sending a black picture.
