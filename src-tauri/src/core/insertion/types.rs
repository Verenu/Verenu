//! What a platform can honestly tell about the caret. Nothing here is a guess.

/// Where the caret is, from the process name or the control's role.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Surface {
    /// Documents, notes, mail, and everything not listed in `surface.rs`.
    Unknown,
    Chat,
    Browser,
    Code,
    Terminal,
    Password,
}

/// What the app reveals right now. `None` means the app did not tell, which is not the same as empty.
#[derive(Clone, Copy, Debug, Default)]
pub struct View<'a> {
    pub left: Option<&'a str>,
    pub right: Option<&'a str>,
    pub selected: Option<&'a str>,
}

/// How much of the user's input this platform can see at all.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InputSight {
    /// `Seen::Input` arrives when a key or the mouse was used, without saying which. Silence therefore proves that
    /// nothing happened.
    Activity,
    /// Nothing is reported. Silence proves nothing.
    Nothing,
}

#[derive(Clone, Copy, Debug)]
pub enum Seen<'a> {
    Input,
    /// The caret is in this window now.
    Window(&'a str),
    /// Seconds passed.
    Elapsed(u64),
}

#[derive(Clone, Copy, Debug)]
pub struct Ctx<'a> {
    pub window: &'a str,
    pub surface: Surface,
    pub lang: &'a str,
    pub very_casual: bool,
    pub sight: InputSight,
}
