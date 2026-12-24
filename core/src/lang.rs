//! The two languages the app speaks.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lang {
    #[default]
    En,
    Es,
}

impl Lang {
    /// From a two-letter code. Anything unknown is English.
    pub fn from_code(code: &str) -> Self {
        if code.starts_with("es") {
            Self::Es
        } else {
            Self::En
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Es => "es",
        }
    }

    pub fn pick<T>(self, english: T, spanish: T) -> T {
        match self {
            Self::En => english,
            Self::Es => spanish,
        }
    }
}

/// Whether readers of both languages know its letters. The map's own font has no others.
pub fn is_latin(text: &str) -> bool {
    let mut letters = text.chars().filter(|c| c.is_alphabetic());
    // The last three are of Azerbaijan, and of Hawaii and Uzbekistan.
    letters.all(|c| matches!(c, '\0'..'\u{250}' | '\u{1e00}'..'\u{1f00}' | 'ə' | 'ʻ' | 'ʼ'))
}
