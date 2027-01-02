#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Surface {
    Unknown,
    Chat,
    Browser,
    Code,
    Terminal,
    Password,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct View<'a> {
    pub left: Option<&'a str>,
    pub right: Option<&'a str>,
    pub selected: Option<&'a str>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InputSight {
    Activity,
    Nothing,
}

#[derive(Clone, Copy, Debug)]
pub enum Seen<'a> {
    Input,
    Window(&'a str),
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
