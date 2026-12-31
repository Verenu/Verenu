//! The pill's window on macOS: a panel that never becomes active, with one layer for the
//! picture. All of it lives on the main thread, like every window of AppKit.
use super::{frame, pointer, read_inbox, send, timer_fired, Message, Pointer, HEIGHT, SCALE, WIDTH};
use crate::pipeline::native_pill::layout::{Button, BUTTONS};
use crate::pipeline::native_pill::pill::Pill;
use crate::pipeline::native_pill::raster::{Area, Canvas};
use crate::pipeline::native_pill::scene::button_box;
use crate::pipeline::native_pill::speech;
use core_foundation::base::TCFType;
use core_foundation::date::CFAbsoluteTimeGetCurrent;
use core_foundation::runloop::{kCFRunLoopCommonModes, CFRunLoop, CFRunLoopTimer, CFRunLoopTimerRef};
use objc2::rc::{autoreleasepool, Allocated, Id};
use objc2::runtime::{AnyClass, AnyObject, AnyProtocol, Bool, ClassBuilder, Sel};
use objc2::{class, msg_send, msg_send_id, sel};
use objc2_foundation::{CGPoint, CGRect, CGSize, NSString};
use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::atomic::Ordering;
use std::sync::OnceLock;
use std::time::Duration;

type Object = Id<AnyObject>;

/// Above other windows and the Dock, like the menu bar's icons.
const LEVEL: isize = 25;
const BORDERLESS: usize = 0;
const NEVER_ACTIVATES: usize = 1 << 7;
/// Every Space, also next to an app in full screen, and not in the window cycle.
const EVERYWHERE: usize = (1 << 0) | (1 << 6) | (1 << 8);
const BUFFERED: usize = 2;
const NO_ANIMATION: isize = 2;
/// Enter and leave, every move, and also while another app is active.
const TRACKING: usize = 0x01 | 0x02 | 0x80 | 0x200;
/// What `preferredFramesPerSecond` was before screens had different rates.
const USUAL_FRAME: f64 = 1.0 / 60.0;
const MEDIUM_PRIORITY: isize = 50;

#[link(name = "QuartzCore", kind = "framework")]
extern "C" {}

#[link(name = "AppKit", kind = "framework")]
extern "C" {
    static NSAccessibilityAnnouncementRequestedNotification: &'static NSString;
    static NSAccessibilityAnnouncementKey: &'static NSString;
    static NSAccessibilityPriorityKey: &'static NSString;
    static NSAccessibilityButtonRole: &'static NSString;
    static NSAccessibilityGroupRole: &'static NSString;
    static NSAppearanceNameAqua: &'static NSString;
    static NSAppearanceNameDarkAqua: &'static NSString;
    static NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification: &'static NSString;
    static NSApplicationDidChangeScreenParametersNotification: &'static NSString;
    fn NSAccessibilityPostNotificationWithUserInfo(element: *const AnyObject, name: &NSString, info: *const AnyObject);
}

#[repr(C)]
struct Queue(c_void);

extern "C" {
    static _dispatch_main_q: Queue;
    fn dispatch_async_f(queue: *const Queue, context: *mut c_void, work: extern "C" fn(*mut c_void));
}

/// Has `read_inbox` called on the main thread, also while a menu is open.
pub(super) fn wake() {
    extern "C" fn run(_: *mut c_void) {
        autoreleasepool(|_| read_inbox());
    }
    unsafe { dispatch_async_f(&raw const _dispatch_main_q, std::ptr::null_mut(), run) };
}

pub(super) fn is_reduced() -> bool {
    unsafe {
        let workspace: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
        msg_send![workspace, accessibilityDisplayShouldReduceMotion]
    }
}

/// Only on the main thread.
pub(crate) fn system_is_dark() -> bool {
    autoreleasepool(|_| unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let appearance: *mut AnyObject = msg_send![app, effectiveAppearance];
        let names = [NSAppearanceNameAqua, NSAppearanceNameDarkAqua];
        let names: *mut AnyObject = msg_send![class!(NSArray), arrayWithObjects: names.as_ptr(), count: names.len()];
        let best: *mut NSString = msg_send![appearance, bestMatchFromAppearancesWithNames: names];
        best.as_ref().is_some_and(|best| best.to_string() == NSAppearanceNameDarkAqua.to_string())
    })
}

/* ---------- the screen ---------- */

/// AppKit counts from the bottom of the first screen, everything else in Verenu from its top.
fn first_screen_height() -> f64 {
    let screens: *mut AnyObject = unsafe { msg_send![class!(NSScreen), screens] };
    let first: *mut AnyObject = unsafe { msg_send![screens, firstObject] };
    if first.is_null() {
        return 0.0;
    }
    let frame: CGRect = unsafe { msg_send![first, frame] };
    frame.size.height
}

/// A window that is not on screen keeps the scale of the last one it was on, so the
/// screen under its middle is asked instead.
fn scale_of(window: &AnyObject) -> f64 {
    unsafe {
        let at: CGRect = msg_send![window, frame];
        let (x, y) = (at.origin.x + at.size.width / 2.0, at.origin.y + at.size.height / 2.0);
        let screens: *mut AnyObject = msg_send![class!(NSScreen), screens];
        let count: usize = msg_send![screens, count];
        for i in 0..count {
            let screen: *mut AnyObject = msg_send![screens, objectAtIndex: i];
            let area: CGRect = msg_send![screen, frame];
            let inside = |at: f64, from: f64, size: f64| (from..from + size).contains(&at);
            if inside(x, area.origin.x, area.size.width) && inside(y, area.origin.y, area.size.height) {
                return msg_send![screen, backingScaleFactor];
            }
        }
        msg_send![window, backingScaleFactor]
    }
}

#[derive(Clone)]
pub(super) struct Shell(Object);

impl Shell {
    pub(super) fn show(&self) {
        // `makeKeyAndOrderFront` would do nothing in an app that is not active.
        let _: () = unsafe { msg_send![&self.0, orderFrontRegardless] };
        self.look_at_scale();
        super::with_host(|host| {
            if host.ticking {
                host.surface.start_ticking();
            }
        });
    }

    pub(super) fn hide(&self) {
        let nothing: *const AnyObject = std::ptr::null();
        let _: () = unsafe { msg_send![&self.0, orderOut: nothing] };
    }

    pub(super) fn place(&self, [x, y]: [i32; 2]) {
        let origin = CGPoint::new(f64::from(x), first_screen_height() - f64::from(y + HEIGHT));
        let _: () = unsafe { msg_send![&self.0, setFrameOrigin: origin] };
        self.look_at_scale();
    }

    pub(super) fn take_clicks(&self, on: bool) {
        let _: () = unsafe { msg_send![&self.0, setIgnoresMouseEvents: !on] };
    }

    fn look_at_scale(&self) {
        if scale_of(&self.0).to_bits() != SCALE.load(Ordering::Relaxed) {
            send(Message::Scale);
        }
    }
}

pub(super) struct Surface {
    window: Object,
    view: Object,
    picture: Object,
    tracking: Object,
    /// Calls back with every refresh of the screen that the pill is on.
    link: Option<Object>,
    timer: Option<CFRunLoopTimer>,
    ticker: Option<CFRunLoopTimer>,
    buttons: Vec<(Button, Object)>,
    label: String,
    said: String,
}

impl Surface {
    pub(super) fn open() -> Result<Self, String> {
        let size = CGSize::new(f64::from(WIDTH), f64::from(HEIGHT));
        let all = CGRect::new(CGPoint::new(0.0, 0.0), size);
        unsafe {
            let window: Allocated<AnyObject> = msg_send_id![class!(NSPanel), alloc];
            let window: Option<Object> = msg_send_id![
                window,
                initWithContentRect: all,
                styleMask: BORDERLESS | NEVER_ACTIVATES,
                backing: BUFFERED,
                defer: false
            ];
            let window = window.ok_or("AppKit made no panel")?;
            let clear: *mut AnyObject = msg_send![class!(NSColor), clearColor];
            // It belongs to Rust, which lets go of it itself.
            let _: () = msg_send![&window, setReleasedWhenClosed: false];
            let _: () = msg_send![&window, setTitle: &*NSString::from_str("Verenu Dictation Pill")];
            let _: () = msg_send![&window, setOpaque: false];
            let _: () = msg_send![&window, setBackgroundColor: clear];
            let _: () = msg_send![&window, setHasShadow: false];
            let _: () = msg_send![&window, setHidesOnDeactivate: false];
            let _: () = msg_send![&window, setBecomesKeyOnlyIfNeeded: true];
            let _: () = msg_send![&window, setAnimationBehavior: NO_ANIMATION];
            let _: () = msg_send![&window, setExcludedFromWindowsMenu: true];
            let _: () = msg_send![&window, setRestorable: false];
            let _: () = msg_send![&window, setLevel: LEVEL];
            let _: () = msg_send![&window, setCollectionBehavior: EVERYWHERE];
            let _: () = msg_send![&window, setIgnoresMouseEvents: true];

            let view: Allocated<AnyObject> = msg_send_id![view_class()?, alloc];
            let view: Option<Object> = msg_send_id![view, initWithFrame: all];
            let view = view.ok_or("AppKit made no view")?;
            let layer: Object = msg_send_id![class!(CALayer), new];
            let picture: Object = msg_send_id![class!(CALayer), new];
            let _: () = msg_send![&layer, addSublayer: &*picture];
            // In this order the layer is ours, and AppKit never draws into it.
            let _: () = msg_send![&view, setLayer: &*layer];
            let _: () = msg_send![&view, setWantsLayer: true];

            let nothing: *const AnyObject = std::ptr::null();
            let tracking: Allocated<AnyObject> = msg_send_id![class!(NSTrackingArea), alloc];
            let tracking: Object = msg_send_id![tracking, initWithRect: all, options: TRACKING, owner: &*view, userInfo: nothing];
            let _: () = msg_send![&view, addTrackingArea: &*tracking];
            let _: () = msg_send![&window, setContentView: &*view];

            let workspace: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
            let center: *mut AnyObject = msg_send![workspace, notificationCenter];
            let _: () = msg_send![
                center,
                addObserver: &*view,
                selector: sel!(verenuMotionChanged:),
                name: NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
                object: nothing
            ];
            let center: *mut AnyObject = msg_send![class!(NSNotificationCenter), defaultCenter];
            let _: () = msg_send![
                center,
                addObserver: &*view,
                selector: sel!(verenuScreensChanged:),
                name: NSApplicationDidChangeScreenParametersNotification,
                object: nothing
            ];

            let class = button_class()?;
            let buttons = BUTTONS
                .into_iter()
                .filter(|button| *button != Button::Sign)
                .map(|button| {
                    let element: Object = msg_send_id![class, new];
                    let _: () = msg_send![&element, setAccessibilityParent: &*view];
                    let _: () = msg_send![&element, setAccessibilityRole: NSAccessibilityButtonRole];
                    let _: () = msg_send![&element, setAccessibilityLabel: &*NSString::from_str(speech::name(button))];
                    let _: () = msg_send![&element, setAccessibilityIdentifier: &*NSString::from_str(&(button as usize).to_string())];
                    (button, element)
                })
                .collect();
            READER.with(|reader| *reader.borrow_mut() = Reader { window: Some(window.clone()), ..Reader::default() });
            Ok(Self {
                window,
                view,
                picture,
                tracking,
                link: None,
                timer: None,
                ticker: None,
                buttons,
                label: String::new(),
                said: String::new(),
            })
        }
    }

    pub(super) fn close(mut self) {
        self.set_timer(None);
        self.stop_ticking();
        READER.with(|reader| *reader.borrow_mut() = Reader::default());
        unsafe {
            let workspace: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
            let center: *mut AnyObject = msg_send![workspace, notificationCenter];
            let _: () = msg_send![center, removeObserver: &*self.view];
            let center: *mut AnyObject = msg_send![class!(NSNotificationCenter), defaultCenter];
            let _: () = msg_send![center, removeObserver: &*self.view];
            let _: () = msg_send![&self.view, removeTrackingArea: &*self.tracking];
            let _: () = msg_send![&self.window, close];
        }
    }

    pub(super) fn shell(&self) -> Shell {
        Shell(self.window.clone())
    }

    /// How many pixels one unit of the canvas has.
    pub(super) fn scale(&self) -> f64 {
        scale_of(&self.window).max(1.0)
    }

    /// Calls `timer_fired` after this long, instead of whenever it was asked to before.
    pub(super) fn set_timer(&mut self, wait: Option<Duration>) {
        extern "C" fn fire(_: CFRunLoopTimerRef, _: *mut c_void) {
            autoreleasepool(|_| timer_fired());
        }
        replace(&mut self.timer, wait.map(|wait| timer(wait.as_secs_f64(), 0.0, fire)));
    }

    /// Calls `frame` once for every screen refresh for as long as it says so.
    pub(super) fn start_ticking(&mut self) {
        extern "C" fn fire(_: CFRunLoopTimerRef, _: *mut c_void) {
            autoreleasepool(|_| tick());
        }
        // Until the first refresh is heard of, and where nobody tells about them.
        if self.ticker.is_none() {
            self.ticker = Some(timer(0.0, USUAL_FRAME, fire));
        }
        unsafe {
            // Since macOS 14. It follows the pill to a screen with another rate. One that is
            // made for a hidden window often stays silent when the window is shown.
            let has_link: bool = msg_send![&self.view, respondsToSelector: sel!(displayLinkWithTarget:selector:)];
            let visible: bool = msg_send![&self.window, isVisible];
            if !has_link || !visible {
                return;
            }
            if self.link.is_none() {
                let link: Object = msg_send_id![&self.view, displayLinkWithTarget: &*self.view, selector: sel!(verenuTick:)];
                let main: *mut AnyObject = msg_send![class!(NSRunLoop), mainRunLoop];
                let modes = kCFRunLoopCommonModes.cast::<AnyObject>();
                let _: () = msg_send![&link, addToRunLoop: main, forMode: modes];
                self.link = Some(link);
            }
            if let Some(link) = &self.link {
                let _: () = msg_send![link, setPaused: false];
            }
        }
    }

    fn rest(&mut self) {
        replace(&mut self.ticker, None);
        if let Some(link) = &self.link {
            let _: () = unsafe { msg_send![link, setPaused: true] };
        }
    }

    /// The link keeps the view alive until it is told that it is over.
    pub(super) fn stop_ticking(&mut self) {
        replace(&mut self.ticker, None);
        if let Some(link) = self.link.take() {
            let _: () = unsafe { msg_send![&link, invalidate] };
        }
    }

    /// Shows the canvas. Only the painted part of it is handed over, which is small.
    pub(super) fn present(&mut self, canvas: &Canvas, _changed: Area) {
        let Area { left, top, right, bottom } = canvas.painted();
        let scale = canvas.width as f64 / f64::from(WIDTH);
        let nothing = left >= right || top >= bottom;
        let image = if nothing { None } else { picture_of(canvas, [left, top, right, bottom].map(|side| side as usize)) };
        unsafe {
            let _: () = msg_send![class!(CATransaction), begin];
            let _: () = msg_send![class!(CATransaction), setDisableActions: true];
            if image.is_some() {
                let [x, y, right, bottom] = [left, top, right, bottom].map(|side| f64::from(side) / scale);
                let place = CGRect::new(CGPoint::new(x, f64::from(HEIGHT) - bottom), CGSize::new(right - x, bottom - y));
                let _: () = msg_send![&self.picture, setContentsScale: scale];
                let _: () = msg_send![&self.picture, setFrame: place];
            }
            let contents = image.as_ref().map_or(std::ptr::null(), |image| image.0.cast::<AnyObject>());
            let _: () = msg_send![&self.picture, setContents: contents];
            let _: () = msg_send![class!(CATransaction), commit];
        }
    }

    /// Puts the names and buttons where the pill has them now.
    pub(super) fn follow(&mut self, pill: &Pill) {
        let engine = pill.engine();
        let label = speech::describe(pill);
        if self.label != label {
            self.label = label;
            let _: () = unsafe { msg_send![&self.view, setAccessibilityLabel: &*NSString::from_str(&self.label)] };
        }
        let mut shown = Vec::new();
        READER.with(|reader| {
            let mut reader = reader.borrow_mut();
            for (button, element) in &self.buttons {
                let place = &mut reader.places[*button as usize];
                *place = engine.enabled[*button as usize].then(|| button_box(engine, *button));
                if place.is_some() {
                    shown.push(element.clone());
                }
            }
            if reader.all != pill.shows_all() {
                reader.all = pill.shows_all();
                if let Some((_, more)) = self.buttons.iter().find(|(button, _)| *button == Button::More) {
                    let name = speech::name_of_more(pill.shows_all());
                    let _: () = unsafe { msg_send![more, setAccessibilityLabel: &*NSString::from_str(name)] };
                }
            }
            reader.children = shown;
        });
    }

    pub(super) fn say(&mut self, text: &str) {
        if self.said == text {
            return;
        }
        self.said = text.to_string();
        if text.is_empty() {
            return;
        }
        let words = NSString::from_str(text);
        unsafe {
            let info: *mut AnyObject = msg_send![class!(NSMutableDictionary), dictionary];
            let priority: *mut AnyObject = msg_send![class!(NSNumber), numberWithInteger: MEDIUM_PRIORITY];
            let _: () = msg_send![info, setObject: &*words, forKey: NSAccessibilityAnnouncementKey];
            let _: () = msg_send![info, setObject: priority, forKey: NSAccessibilityPriorityKey];
            NSAccessibilityPostNotificationWithUserInfo(&*self.window, NSAccessibilityAnnouncementRequestedNotification, info);
        }
    }
}

fn tick() {
    if !frame() {
        super::HOST.with(|host| {
            if let Some(host) = host.borrow_mut().as_mut() {
                host.surface.rest();
            }
        });
    }
}

fn timer(wait: f64, every: f64, call: extern "C" fn(CFRunLoopTimerRef, *mut c_void)) -> CFRunLoopTimer {
    unsafe {
        let timer = CFRunLoopTimer::new(CFAbsoluteTimeGetCurrent() + wait, every, 0, 0, call, std::ptr::null_mut());
        CFRunLoop::get_main().add_timer(&timer, kCFRunLoopCommonModes);
        timer
    }
}

fn replace(slot: &mut Option<CFRunLoopTimer>, by: Option<CFRunLoopTimer>) {
    if let Some(old) = std::mem::replace(slot, by) {
        unsafe { core_foundation::runloop::CFRunLoopTimerInvalidate(old.as_concrete_TypeRef()) };
    }
}

/* ---------- the picture ---------- */

/// Blue, green, red, alpha, with the colors already multiplied.
const FORMAT: u32 = (2 << 12) | 2;

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    static kCGColorSpaceSRGB: *const c_void;
    fn CGColorSpaceCreateWithName(name: *const c_void) -> *mut c_void;
    fn CGDataProviderCreateWithCFData(data: *const c_void) -> *mut c_void;
    #[allow(clippy::too_many_arguments)]
    fn CGImageCreate(
        width: usize,
        height: usize,
        bits: usize,
        pixel_bits: usize,
        row: usize,
        space: *const c_void,
        format: u32,
        data: *const c_void,
        decode: *const f64,
        smooth: bool,
        intent: i32,
    ) -> *mut c_void;
}

extern "C" {
    fn CFRelease(object: *const c_void);
}

struct Image(*mut c_void);

impl Drop for Image {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) };
    }
}

/// The page's colors are sRGB, and the screen's own are wider, so the picture says so too.
fn picture_of(canvas: &Canvas, [left, top, right, bottom]: [usize; 4]) -> Option<Image> {
    static SPACE: OnceLock<usize> = OnceLock::new();
    let space = *SPACE.get_or_init(|| unsafe { CGColorSpaceCreateWithName(kCGColorSpaceSRGB) as usize }) as *const c_void;
    let (width, height) = (right - left, bottom - top);
    let mut pixels = Vec::with_capacity(width * height * 4);
    for row in canvas.pixels.chunks_exact(canvas.width * 4).take(bottom).skip(top) {
        pixels.extend_from_slice(&row[left * 4..right * 4]);
    }
    let data = core_foundation::data::CFData::from_arc(std::sync::Arc::new(pixels));
    unsafe {
        let source = CGDataProviderCreateWithCFData(data.as_concrete_TypeRef().cast());
        if source.is_null() {
            return None;
        }
        let image = CGImageCreate(width, height, 8, 32, width * 4, space, FORMAT, source, std::ptr::null(), false, 0);
        CFRelease(source);
        (!image.is_null()).then(|| Image(image))
    }
}

/* ---------- what AppKit calls ---------- */

/// What a screen reader is told. It asks from inside AppKit, so this is apart from the pill.
#[derive(Default)]
struct Reader {
    window: Option<Object>,
    children: Vec<Object>,
    places: [Option<[f64; 4]>; BUTTONS.len()],
    all: bool,
}

thread_local! {
    static READER: RefCell<Reader> = RefCell::default();
}

fn at(event: *mut AnyObject) -> [f64; 2] {
    let at: CGPoint = unsafe { msg_send![event, locationInWindow] };
    [at.x, f64::from(HEIGHT) - at.y]
}

extern "C" fn yes(_: &AnyObject, _: Sel) -> Bool {
    Bool::YES
}

extern "C" fn accepts_first_mouse(_: &AnyObject, _: Sel, _: *mut AnyObject) -> Bool {
    Bool::YES
}

extern "C" fn entered(_: &AnyObject, _: Sel, event: *mut AnyObject) {
    pointer(Pointer::Entered(at(event)));
}

extern "C" fn moved(_: &AnyObject, _: Sel, event: *mut AnyObject) {
    pointer(Pointer::Moved(at(event)));
}

extern "C" fn left(_: &AnyObject, _: Sel, _: *mut AnyObject) {
    pointer(Pointer::Left);
}

extern "C" fn pressed(_: &AnyObject, _: Sel, event: *mut AnyObject) {
    pointer(Pointer::Pressed(at(event)));
}

extern "C" fn released(_: &AnyObject, _: Sel, event: *mut AnyObject) {
    pointer(Pointer::Released(at(event)));
}

extern "C" fn ticked(_: &AnyObject, _: Sel, _: *mut AnyObject) {
    super::HOST.with(|host| {
        if let Some(host) = host.borrow_mut().as_mut() {
            replace(&mut host.surface.ticker, None);
        }
    });
    tick();
}

extern "C" fn motion_changed(_: &AnyObject, _: Sel, _: *mut AnyObject) {
    send(Message::Motion);
}

/// Also when the Dock moved or changed its size.
extern "C" fn screens_changed(_: &AnyObject, _: Sel, _: *mut AnyObject) {
    send(Message::Screens);
}

extern "C" fn scale_changed(this: &AnyObject, _: Sel) {
    let _: () = unsafe { msg_send![super(this, class!(NSView)), viewDidChangeBackingProperties] };
    send(Message::Scale);
}

extern "C" fn appearance_changed(this: &AnyObject, _: Sel) {
    let _: () = unsafe { msg_send![super(this, class!(NSView)), viewDidChangeEffectiveAppearance] };
    send(Message::Theme);
}

extern "C" fn role(_: &AnyObject, _: Sel) -> *const NSString {
    unsafe { NSAccessibilityGroupRole }
}

extern "C" fn children(_: &AnyObject, _: Sel) -> *mut AnyObject {
    READER.with(|reader| {
        let children: Vec<*const AnyObject> = reader.borrow().children.iter().map(|child| &**child as *const _).collect();
        unsafe { msg_send![class!(NSArray), arrayWithObjects: children.as_ptr(), count: children.len()] }
    })
}

fn button_of(element: &AnyObject) -> Option<Button> {
    let name: *mut NSString = unsafe { msg_send![element, accessibilityIdentifier] };
    BUTTONS.get(unsafe { name.as_ref() }?.to_string().parse::<usize>().ok()?).copied()
}

extern "C" fn press(this: &AnyObject, _: Sel) -> Bool {
    let Some(button) = button_of(this) else { return Bool::NO };
    send(Message::Press(button));
    Bool::YES
}

/// On the screen, counted from its bottom.
extern "C" fn button_frame(this: &AnyObject, _: Sel) -> CGRect {
    READER.with(|reader| {
        let reader = reader.borrow();
        let place = button_of(this).and_then(|button| reader.places[button as usize]);
        let (Some([x, y, width, height]), Some(window)) = (place, &reader.window) else {
            return CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(0.0, 0.0));
        };
        let window: CGRect = unsafe { msg_send![window, frame] };
        let origin = CGPoint::new(window.origin.x + x, window.origin.y + f64::from(HEIGHT) - y - height);
        CGRect::new(origin, CGSize::new(width, height))
    })
}

fn view_class() -> Result<&'static AnyClass, String> {
    static CLASS: OnceLock<Option<&'static AnyClass>> = OnceLock::new();
    CLASS
        .get_or_init(|| {
            let mut class = ClassBuilder::new("VerenuPillView", class!(NSView))?;
            type Event<'a> = extern "C" fn(&'a AnyObject, Sel, *mut AnyObject);
            unsafe {
                class.add_method(sel!(acceptsFirstMouse:), accepts_first_mouse as extern "C" fn(_, _, _) -> _);
                for (name, call) in [
                    (sel!(mouseEntered:), entered as Event<'_>),
                    (sel!(mouseMoved:), moved),
                    (sel!(mouseDragged:), moved),
                    (sel!(mouseExited:), left),
                    (sel!(mouseDown:), pressed),
                    (sel!(mouseUp:), released),
                    (sel!(verenuTick:), ticked),
                    (sel!(verenuMotionChanged:), motion_changed),
                    (sel!(verenuScreensChanged:), screens_changed),
                ] {
                    class.add_method(name, call);
                }
                class.add_method(sel!(viewDidChangeBackingProperties), scale_changed as extern "C" fn(_, _));
                class.add_method(sel!(viewDidChangeEffectiveAppearance), appearance_changed as extern "C" fn(_, _));
                class.add_method(sel!(isAccessibilityElement), yes as extern "C" fn(_, _) -> _);
                class.add_method(sel!(accessibilityRole), role as extern "C" fn(_, _) -> _);
                class.add_method(sel!(accessibilityChildren), children as extern "C" fn(_, _) -> _);
            }
            Some(class.register())
        })
        .ok_or_else(|| "the name of the pill's view is taken".into())
}

fn button_class() -> Result<&'static AnyClass, String> {
    static CLASS: OnceLock<Option<&'static AnyClass>> = OnceLock::new();
    CLASS
        .get_or_init(|| {
            let mut class = ClassBuilder::new("VerenuPillButton", class!(NSAccessibilityElement))?;
            if let Some(protocol) = AnyProtocol::get("NSAccessibilityButton") {
                class.add_protocol(protocol);
            }
            unsafe {
                class.add_method(sel!(accessibilityPerformPress), press as extern "C" fn(_, _) -> _);
                class.add_method(sel!(accessibilityFrame), button_frame as extern "C" fn(_, _) -> _);
                class.add_method(sel!(isAccessibilityEnabled), yes as extern "C" fn(_, _) -> _);
            }
            Some(class.register())
        })
        .ok_or_else(|| "the name of the pill's buttons is taken".into())
}
