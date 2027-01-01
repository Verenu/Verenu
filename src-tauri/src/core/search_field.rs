//! Is the field with the caret a search box? One pure decision for every platform.
//!
//! The platform readers hand over what the app says about the field, never what is in it. Nothing here is logged.
//! The order matters, and a doubtful field is normal text:
//!
//! | Field | Decision | Why |
//! | --- | --- | --- |
//! | Address bar | search | A period breaks an address as well as a query |
//! | "Ask anything", "Search or ask AI" | normal | A prompt reads better with punctuation, even if the app calls it a search box |
//! | Chat and message boxes | normal | They have no search role |
//! | Find | search | A period that nobody said makes the search fail |
//! | Replace | normal | The text goes into the document as it is |
//! | Code editors, terminals | only with a real search role | Every mark can matter there |
use crate::core::insertion::Surface;

/// What an app says about a field.
#[derive(Clone, Copy, Debug, Default)]
pub struct Signals<'a> {
    /// Words the app's author wrote to name the kind of field: ARIA role, input type, accessibility subrole,
    /// automation ID, view ID, or window class.
    pub kinds: &'a [&'a str],
    /// What a screen reader would say, and the placeholder. Never the value.
    pub labels: &'a [&'a str],
    pub multiline: bool,
    /// The field offers suggestions, as the search boxes of Google and Bing do.
    pub combobox: bool,
}

/// Where a browser takes an address or a search.
const ADDRESS_BARS: &[&str] = &[
    "omniboxview",
    "omniboxviewviews",
    "urlbar",
    "urlbar-input",
    "urlbar-entry",
    "addresseditbox",
    "web_browser_address_and_search_field",
    "url_bar",
    "mozac_browser_toolbar_edit_url_view",
];
/// ARIA and Android `searchbox`, the Mac subrole, the HTML input type, the boxes of Start, File Explorer and
/// Settings, and the view of Android's own search widget.
const SEARCH_KINDS: &[&str] = &[
    "searchbox",
    "axsearchfield",
    "input-type:search",
    "searchtextbox",
    "searcheditbox",
    "fileexplorersearchbox",
    "commandsearchtextbox",
    "search_src_text",
];
/// A field that takes a request in full sentences.
const ASKS: &str = "ask asks ai ki ia prompt copilot chatgpt gemini claude assistant assistent asistente frag frage fragen demander demandez pregunta preguntar pergunte perguntar chiedi chiedere vraag vragen zapytaj spytaj fråga spørg spør спросить спросите спроси";
const ASKS_CJK: &[&str] = &["質問", "询问", "提问", "詢問", "问我", "질문"];
const REPLACES: &str = "replace replacement ersetzen remplacer reemplazar sostituisci substituir vervangen zamień ersätt erstat erstatt nahradit заменить замена замінити";
const REPLACES_CJK: &[&str] = &["置換", "替换", "替換", "바꾸기"];
/// A label that starts or ends with one of these names a search box.
const SEARCH_WORDS: &str = "search suche suchen durchsuchen rechercher recherche chercher buscar busca búsqueda buscador ricerca pesquisar pesquisa procurar zoek zoeken szukaj wyszukaj wyszukiwanie sök søg søk hledat hledej vyhledat vyhledávání hľadať поиск искать найти пошук шукати знайти αναζήτηση telusuri pencarian arama haku etsi hae keresés căutare caută بحث חיפוש חפש";
/// Search words that are also other words, so they must be the whole label.
const SEARCH_WORDS_ALONE: &str = "find cerca cari ara";
const FIND_LABELS: &[&str] = &["find in page", "find in document", "find in this page", "tìm kiếm"];
const SEARCH_CJK: &[&str] = &["検索", "搜索", "搜尋", "搜寻", "查找", "검색", "खोज", "ค้นหา"];
/// "Search engine name", "Description of the search": a form about a search.
const ABOUT_A_SEARCH: &str = "engine engines result results description title url name save saved rename template";

fn listed(list: &str, word: &str) -> bool {
    list.split(' ').any(|entry| entry == word)
}

struct Label {
    text: String,
    words: Vec<String>,
}

impl Label {
    fn new(label: &str) -> Self {
        let text = label.trim().trim_end_matches(['.', '…', ':', ' ']).to_lowercase();
        let words = text
            .split(|c: char| !c.is_alphanumeric() && !matches!(c, '\u{300}'..='\u{36f}'))
            .filter(|word| !word.is_empty())
            .map(str::to_string)
            .collect();
        Self { text, words }
    }

    fn says(&self, words: &str, parts: &[&str]) -> bool {
        self.words.iter().any(|word| listed(words, word)) || parts.iter().any(|part| self.text.contains(part))
    }

    fn names_a_search(&self) -> bool {
        // A label is short. Anything longer is an explanation or a value that the app shows as the name.
        let (Some(first), Some(last)) = (self.words.first(), self.words.last()) else { return false };
        if self.words.len() > 8 || self.text.chars().count() > 70 {
            return false;
        }
        if FIND_LABELS.contains(&self.text.as_str()) {
            return true;
        }
        if self.words.len() == 1 && listed(SEARCH_WORDS_ALONE, first) {
            return true;
        }
        if SEARCH_CJK.iter().any(|word| self.text.starts_with(word) || self.text.ends_with(word)) {
            return true;
        }
        let about = |word: &String, before: Option<&String>| {
            listed(ABOUT_A_SEARCH, word) && before.is_none_or(|before| !matches!(before.as_str(), "by" | "or" | "and"))
        };
        let form = (0..self.words.len()).any(|i| about(&self.words[i], i.checked_sub(1).map(|i| &self.words[i])));
        !form && (listed(SEARCH_WORDS, first) || self.words.len() <= 4 && listed(SEARCH_WORDS, last))
    }
}

/// How sure it is that a field is a search box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Evidence {
    #[default]
    None,
    /// Only its label says so.
    Label,
    /// The app marked it as one.
    Kind,
}

impl Evidence {
    pub fn is_search(self, surface: Surface) -> bool {
        match self {
            Evidence::None => false,
            Evidence::Label => !matches!(surface, Surface::Code | Surface::Terminal | Surface::Password),
            Evidence::Kind => surface != Surface::Password,
        }
    }
}

/// Decides from the field itself. `None` means that only its surroundings can tell. Looking at them takes more
/// questions to the app, so a reader does that only then, and calls `inside_search_area` with the answer.
pub fn look(signals: &Signals) -> Option<Evidence> {
    let kind = |list: &[&str]| signals.kinds.iter().any(|kind| list.contains(&kind.trim().to_lowercase().as_str()));
    if kind(ADDRESS_BARS) {
        return Some(Evidence::Kind);
    }
    let labels: Vec<Label> = signals.labels.iter().map(|label| Label::new(label)).collect();
    if labels.iter().any(|label| label.says(ASKS, ASKS_CJK) || label.says(REPLACES, REPLACES_CJK)) {
        return Some(Evidence::None);
    }
    if kind(SEARCH_KINDS) {
        return Some(Evidence::Kind);
    }
    if signals.multiline {
        return if signals.combobox { None } else { Some(Evidence::None) };
    }
    labels.iter().any(Label::names_a_search).then_some(Evidence::Label)
}

/// `inside` says whether a part of the page that is marked as its search is around the field.
pub fn inside_search_area(inside: bool) -> Evidence {
    if inside { Evidence::Kind } else { Evidence::None }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn search_in(signals: Signals, area: bool, surface: Surface) -> bool {
        look(&signals).unwrap_or_else(|| inside_search_area(area)).is_search(surface)
    }
    fn search(signals: Signals) -> bool {
        search_in(signals, false, Surface::Browser)
    }
    fn kind(kind: &str) -> bool {
        search(Signals { kinds: &[kind], ..Signals::default() })
    }
    fn label(label: &str) -> bool {
        search(Signals { labels: &[label], ..Signals::default() })
    }

    #[test]
    fn what_apps_report_about_their_search_boxes() {
        for reported in [
            // Windows: Start, File Explorer, the ARIA role of <input type=search>, Chrome's address bar
            "SearchTextBox", "SearchEditBox", "FileExplorerSearchBox", "CommandSearchTextBox", "searchbox", "OmniboxViewViews",
            // macOS: NSSearchField and WebKit, Safari's address bar
            "AXSearchField", "WEB_BROWSER_ADDRESS_AND_SEARCH_FIELD",
            // Linux and Firefox
            "input-type:search", "urlbar-input",
            // Android
            "search_src_text", "searchBox", "url_bar",
        ] {
            assert!(kind(reported), "{reported}");
        }
        for reported in ["textbox", "AXTextField", "input-type:text", "TextBox", "RichEditD2DPT", "research_notes", ""] {
            assert!(!kind(reported), "{reported}");
        }
    }

    #[test]
    fn labels_count_when_nothing_better_exists() {
        for name in [
            "Search", "Search…", "Search Wikipedia", "Search mail", "Search messages", "Search by name or email",
            "Site search", "Spotlight Search", "Find", "Find in page", "Suche", "Dateien suchen", "In Gmail suchen",
            "Rechercher", "Rechercher dans les messages", "Buscar", "Buscar en Gmail", "Cerca", "Pesquisar", "Zoeken",
            "Szukaj", "Поиск", "Αναζήτηση", "検索", "Google で検索", "搜索", "검색", "بحث", "Ara", "Tìm kiếm",
        ] {
            assert!(label(name), "{name}");
        }
        for name in [
            "", "Message", "Write a message", "Type a message", "Research notes", "Comment", "Subject", "To",
            "Search engine name", "Name of the search engine", "Saved search name", "Search results title",
            "Description of your search", "Find a time that works for you", "Cerca de mí", "Findings",
            "Use this field to describe in a few sentences what your search for a flat was like",
        ] {
            assert!(!label(name), "{name}");
        }
    }

    #[test]
    fn a_box_that_takes_questions_is_normal_text_even_with_a_search_role() {
        for name in [
            "Ask anything", "Search or ask AI anything", "Ask AI", "Search or ask Copilot", "Frag etwas",
            "Demandez à l'IA", "Pregunta lo que quieras", "询问任何问题", "何でも質問",
        ] {
            let signals = Signals { kinds: &["searchbox"], labels: &[name], ..Signals::default() };
            assert!(!search_in(signals, true, Surface::Browser), "{name}");
        }
        // The address bar stays one, whatever its placeholder advertises.
        assert!(search(Signals {
            kinds: &["OmniboxViewViews"],
            labels: &["Address and search bar", "Ask Google or type a URL"],
            ..Signals::default()
        }));
    }

    #[test]
    fn find_is_a_search_and_replace_is_not() {
        assert!(label("Find"));
        for name in ["Replace", "Replace with", "Search and replace", "Ersetzen", "Remplacer par", "置換"] {
            assert!(!label(name), "{name}");
            let signals = Signals { kinds: &["AXSearchField"], labels: &[name], ..Signals::default() };
            assert!(!search(signals), "{name}");
        }
    }

    #[test]
    fn several_lines_need_more_than_a_label() {
        let several = Signals { multiline: true, labels: &["Search"], ..Signals::default() };
        assert!(!search(several));
        assert!(!search_in(several, true, Surface::Browser));
        // Google and Bing use a text area with suggestions, inside the search part of the page.
        assert!(search_in(Signals { combobox: true, ..several }, true, Surface::Browser));
        assert!(!search(Signals { combobox: true, ..several }));
        assert!(search(Signals { kinds: &["searchbox"], ..several }));
    }

    #[test]
    fn editors_terminals_and_passwords() {
        let named = Signals { labels: &["Search"], ..Signals::default() };
        let real = Signals { kinds: &["searchbox"], ..Signals::default() };
        for surface in [Surface::Code, Surface::Terminal] {
            assert!(!search_in(named, false, surface));
            assert!(search_in(real, false, surface));
        }
        assert!(search_in(named, false, Surface::Chat));
        assert!(!search_in(real, false, Surface::Password));
    }

    #[test]
    fn the_surroundings_are_only_asked_about_when_they_decide() {
        assert_eq!(look(&Signals::default()), None);
        assert!(search_in(Signals::default(), true, Surface::Browser));
        assert_eq!(look(&Signals { multiline: true, ..Signals::default() }), Some(Evidence::None));
        assert_eq!(look(&Signals { labels: &["Search"], ..Signals::default() }), Some(Evidence::Label));
        assert_eq!(look(&Signals { labels: &["Ask anything"], ..Signals::default() }), Some(Evidence::None));
    }
}
