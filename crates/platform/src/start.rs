//! The page URG opens on once it has loaded (D168), as VISION's start and empty library describe it: the page the
//! player picked, the page they left last time, or a welcome page with four ways in when the library is still
//! empty on the first launch. There is no title screen or start animation for now.
//!
//! ```
//! use urg_platform::start::{start, Context, Page, Start, StartPage, WELCOME};
//!
//! let first = Context { is_first_launch: true, is_library_empty: true, ..Context::default() };
//! assert_eq!(start(StartPage::default(), &first), Start::Welcome(WELCOME.to_vec()));
//! let later = Context { last: Some(Page::Tools), ..Context::default() };
//! assert_eq!(start(StartPage::Last, &later), Start::Page(Page::Tools));
//! ```

use serde::{Deserialize, Serialize};

/// A page of the main navigation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Page {
    /// The local library.
    Library,
    /// The online library.
    Online,
    /// Recently played charts.
    Recent,
    /// The chart editor.
    Editor,
    /// Conversion, analysis, batch work and the skin editor.
    Tools,
    /// Installed skins, templates and plugins.
    Resources,
    /// The account, scores, replays and statistics.
    Profile,
    /// Settings.
    Settings,
}

/// Where the player wants URG to open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartPage {
    /// The local library, the default.
    #[default]
    Library,
    /// The online library.
    Online,
    /// Recently played charts.
    Recent,
    /// The chart editor.
    Editor,
    /// The page the player was on when URG last closed.
    Last,
}

/// A way in offered on the welcome page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Entry {
    /// Open a chart file to look at it without adding it to the library.
    OpenFile,
    /// Import charts into the library.
    Import,
    /// Browse the online library.
    BrowseOnline,
    /// Start a new chart project.
    NewProject,
}

/// The four ways in of the welcome page, in order.
pub const WELCOME: [Entry; 4] = [Entry::OpenFile, Entry::Import, Entry::BrowseOnline, Entry::NewProject];

/// What the host knows when URG has loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Context {
    /// The page the player was on when URG last closed, if it was saved.
    pub last: Option<Page>,
    /// Whether URG has never run on this device, or its data was reset.
    pub is_first_launch: bool,
    /// Whether the local library has no chart.
    pub is_library_empty: bool,
    /// Whether offline mode is on, so the online library cannot be reached.
    pub is_offline: bool,
}

/// What URG opens on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "start", content = "with")]
pub enum Start {
    /// A page.
    Page(Page),
    /// The welcome page with these ways in.
    Welcome(Vec<Entry>),
}

/// What URG opens on under the player's `setting`: the welcome page on a first launch with an empty library,
/// whatever the setting, without the online library under offline mode; otherwise the page the setting names, the
/// last page for [`StartPage::Last`] or the library when none was saved, and the library instead of the online
/// library, or of a last page that was online, under offline mode.
pub fn start(setting: StartPage, context: &Context) -> Start {
    if context.is_first_launch && context.is_library_empty {
        let entries = WELCOME
            .into_iter()
            .filter(|entry| !(context.is_offline && *entry == Entry::BrowseOnline))
            .collect();
        return Start::Welcome(entries);
    }
    let page = match setting {
        StartPage::Library => Page::Library,
        StartPage::Online => Page::Online,
        StartPage::Recent => Page::Recent,
        StartPage::Editor => Page::Editor,
        StartPage::Last => context.last.unwrap_or(Page::Library),
    };
    Start::Page(if context.is_offline && page == Page::Online {
        Page::Library
    } else {
        page
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_launch_with_an_empty_library_welcomes() {
        let context = Context {
            is_first_launch: true,
            is_library_empty: true,
            ..Context::default()
        };
        assert_eq!(start(StartPage::Editor, &context), Start::Welcome(WELCOME.to_vec()));
        let offline = Context {
            is_offline: true,
            ..context
        };
        assert_eq!(
            start(StartPage::Library, &offline),
            Start::Welcome(vec![Entry::OpenFile, Entry::Import, Entry::NewProject])
        );
        let later = Context {
            is_first_launch: false,
            ..context
        };
        assert_eq!(start(StartPage::Library, &later), Start::Page(Page::Library));
    }

    #[test]
    fn the_setting_picks_the_page() {
        let context = Context::default();
        assert_eq!(start(StartPage::Recent, &context), Start::Page(Page::Recent));
        assert_eq!(start(StartPage::Online, &context), Start::Page(Page::Online));
        assert_eq!(start(StartPage::Last, &context), Start::Page(Page::Library));
        let last = Context {
            last: Some(Page::Settings),
            ..context
        };
        assert_eq!(start(StartPage::Last, &last), Start::Page(Page::Settings));
    }

    #[test]
    fn offline_mode_opens_the_library_in_place_of_the_online_one() {
        let context = Context {
            last: Some(Page::Online),
            is_offline: true,
            ..Context::default()
        };
        assert_eq!(start(StartPage::Online, &context), Start::Page(Page::Library));
        assert_eq!(start(StartPage::Last, &context), Start::Page(Page::Library));
    }

    #[test]
    fn starts_read_and_write_json() {
        let context: Context = serde_json::from_str(r#"{"last": "editor"}"#).unwrap();
        assert_eq!(context.last, Some(Page::Editor));
        assert_eq!(
            serde_json::to_string(&start(StartPage::Last, &context)).unwrap(),
            r#"{"start":"page","with":"editor"}"#
        );
        let setting: StartPage = serde_json::from_str(r#""last""#).unwrap();
        assert_eq!(setting, StartPage::Last);
    }
}
