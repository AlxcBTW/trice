//! Windows: what the user does, read from UI Automation's events (ADR 0034).
//!
//! A thread of its own subscribes to focus changes, invokes, selections,
//! opened windows and value changes of every app, and hands each one, as an
//! anchor and the text of a field, to the recorder's list. It only listens:
//! nothing here operates an app.

use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};

use trice_core::{Anchor, Kind, Watched};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IUIAutomation, IUIAutomationElement, IUIAutomationEventHandler, IUIAutomationEventHandler_Impl,
    IUIAutomationFocusChangedEventHandler, IUIAutomationFocusChangedEventHandler_Impl,
    IUIAutomationPropertyChangedEventHandler, IUIAutomationPropertyChangedEventHandler_Impl,
    IUIAutomationValuePattern, TreeScope_Subtree, UIA_EVENT_ID, UIA_Invoke_InvokedEventId,
    UIA_PROPERTY_ID, UIA_SelectionItem_ElementSelectedEventId, UIA_ValuePatternId,
    UIA_ValueValuePropertyId, UIA_Window_WindowOpenedEventId,
};
use windows::core::{Ref, implement};
use windows_sys::Win32::System::Threading::GetCurrentProcessId;

use super::{automation, path_of_process};
use crate::app_name_from_path;

/// How long a call to an app may take while recording, in ms.
const PATIENCE_MS: u32 = 1_000;
/// The most ancestors an anchor's path keeps.
const DEPTH: usize = 12;

/// The events recorded so far.
pub(crate) type Sink = Arc<Mutex<Vec<Watched>>>;

/// A running subscription; dropping it unsubscribes.
pub(crate) struct Watch {
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub(crate) fn watch(sink: Sink) -> Result<Watch, String> {
    let (stop, stopped) = mpsc::channel::<()>();
    let (ready, started) = mpsc::channel::<Result<(), String>>();
    let thread = thread::Builder::new()
        .name("trice-watch".into())
        .spawn(move || {
            let subscribed = subscribe(&sink);
            let _ = ready.send(subscribed.as_ref().map(|_| ()).map_err(Clone::clone));
            if let Ok(automation) = subscribed {
                // Waits until the recorder is dropped.
                let _ = stopped.recv();
                // SAFETY: removes what `subscribe` added, on the same object.
                unsafe {
                    let _ = automation.RemoveAllEventHandlers();
                }
            }
        })
        .map_err(|e| format!("Watching could not start: {e}"))?;
    started
        .recv()
        .map_err(|_| "Watching could not start.".to_owned())??;
    Ok(Watch {
        stop: Some(stop),
        thread: Some(thread),
    })
}

fn subscribe(sink: &Sink) -> Result<IUIAutomation, String> {
    let automation = automation(PATIENCE_MS).ok_or("UI Automation is not available.")?;
    // SAFETY: calls on COM objects made on this thread; the handlers are
    // reference counted and live until they are removed.
    unsafe {
        let root = automation
            .GetRootElement()
            .map_err(|e| format!("The desktop could not be read: {e}"))?;
        let failed = |e: windows::core::Error| format!("Watching could not start: {e}");
        let focus: IUIAutomationFocusChangedEventHandler = Focus(sink.clone()).into();
        let value: IUIAutomationPropertyChangedEventHandler = Value(sink.clone()).into();
        let each: IUIAutomationEventHandler = Each(sink.clone()).into();
        automation
            .AddFocusChangedEventHandler(None, &focus)
            .map_err(failed)?;
        for event in [
            UIA_Invoke_InvokedEventId,
            UIA_SelectionItem_ElementSelectedEventId,
            UIA_Window_WindowOpenedEventId,
        ] {
            automation
                .AddAutomationEventHandler(event, &root, TreeScope_Subtree, None, &each)
                .map_err(failed)?;
        }
        automation
            .AddPropertyChangedEventHandlerNativeArray(
                &root,
                TreeScope_Subtree,
                None,
                &value,
                &[UIA_ValueValuePropertyId],
            )
            .map_err(failed)?;
    }
    Ok(automation)
}

#[implement(IUIAutomationFocusChangedEventHandler)]
struct Focus(Sink);

impl IUIAutomationFocusChangedEventHandler_Impl for Focus_Impl {
    fn HandleFocusChangedEvent(
        &self,
        sender: Ref<'_, IUIAutomationElement>,
    ) -> windows::core::Result<()> {
        if let Some(anchor) = sender.as_ref().and_then(anchor) {
            push(&self.0, Watched::Focused { anchor });
        }
        Ok(())
    }
}

#[implement(IUIAutomationEventHandler)]
struct Each(Sink);

impl IUIAutomationEventHandler_Impl for Each_Impl {
    fn HandleAutomationEvent(
        &self,
        sender: Ref<'_, IUIAutomationElement>,
        event: UIA_EVENT_ID,
    ) -> windows::core::Result<()> {
        let Some(anchor) = sender.as_ref().and_then(anchor) else {
            return Ok(());
        };
        let seen = if event == UIA_Invoke_InvokedEventId {
            Watched::Invoked { anchor }
        } else if event == UIA_SelectionItem_ElementSelectedEventId {
            Watched::Selected { anchor }
        } else {
            Watched::Opened { anchor }
        };
        push(&self.0, seen);
        Ok(())
    }
}

#[implement(IUIAutomationPropertyChangedEventHandler)]
struct Value(Sink);

impl IUIAutomationPropertyChangedEventHandler_Impl for Value_Impl {
    fn HandlePropertyChangedEvent(
        &self,
        sender: Ref<'_, IUIAutomationElement>,
        _property: UIA_PROPERTY_ID,
        _value: &VARIANT,
    ) -> windows::core::Result<()> {
        let Some(element) = sender.as_ref() else {
            return Ok(());
        };
        let Some(anchor) = anchor(element) else {
            return Ok(());
        };
        // A password field's text is never read, not even to drop it.
        let text = match anchor.is_secret() {
            true => String::new(),
            // SAFETY: calls on a COM object, on the thread that got it.
            false => unsafe {
                element
                    .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                    .and_then(|value| value.CurrentValue())
                    .map(|text| text.to_string())
                    .unwrap_or_default()
            },
        };
        push(&self.0, Watched::Typed { anchor, text });
        Ok(())
    }
}

fn push(sink: &Sink, event: Watched) {
    sink.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(event);
}

thread_local! {
    /// UI Automation for the thread an event arrives on, made on first use.
    static READING: Option<IUIAutomation> = automation(PATIENCE_MS);
}

/// Where `element` is, as an anchor; `None` for Trice's own windows and for
/// what cannot be read.
fn anchor(element: &IUIAutomationElement) -> Option<Anchor> {
    READING.with(|automation| {
        let automation = automation.as_ref()?;
        // SAFETY: calls on COM objects, on the thread that got them.
        unsafe {
            if element.CurrentProcessId().ok()? as u32 == GetCurrentProcessId() {
                return None;
            }
            let text = |value: windows::core::Result<windows::core::BSTR>| {
                value.map(|s| s.to_string()).unwrap_or_default()
            };
            let walker = automation.ControlViewWalker().ok()?;
            let root = automation.GetRootElement().ok()?;
            let mut path = Vec::new();
            let mut top = element.clone();
            for _ in 0..DEPTH {
                let Ok(parent) = walker.GetParentElement(&top) else {
                    break;
                };
                if automation
                    .CompareElements(&parent, &root)
                    .is_ok_and(|same| same.as_bool())
                {
                    break;
                }
                path.push(text(top.CurrentName()));
                top = parent;
            }
            path.reverse();
            let window = text(top.CurrentName());
            let app = path_of_process(top.CurrentProcessId().ok()? as u32)
                .map(|path| app_name_from_path(&path))
                .unwrap_or_default();
            let kind = super::apps::kind(element.CurrentControlType().ok()?).unwrap_or(Kind::Group);
            Some(Anchor {
                app,
                window,
                control: kind.word().to_owned(),
                name: text(element.CurrentName()),
                automation_id: text(element.CurrentAutomationId()),
                path,
                secret: element.CurrentIsPassword().is_ok_and(|yes| yes.as_bool()),
            })
        }
    })
}
