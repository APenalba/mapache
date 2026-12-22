use crate::geo::LatLon;
use crate::http::{Request, Response};
use crate::lang::Lang;
use crate::route::Place;
use crate::service::{Provider, Turns};

/// Places for a text that is still being typed.
#[derive(Default)]
pub struct Search {
    text: String,
    /// What the request in flight is about, and whether it is for a destination.
    asked: Option<(String, Provider, bool)>,
    found: Vec<Place>,
    found_for: String,
    failed: bool,
    turns: Turns,
    /// The text came from a link: set out for the first result.
    is_destination: bool,
}

pub struct SearchState<'a> {
    pub text: &'a str,
    pub places: &'a [Place],
    pub searching: bool,
    pub failed: bool,
}

impl Search {
    pub fn type_text(&mut self, text: &str) {
        // Clearing the field is no reason to forget a link that was just opened.
        if text.is_empty() && self.is_destination {
            return;
        }
        self.text = text.trim().into();
        (self.failed, self.is_destination) = (false, false);
        if self.text.is_empty() {
            self.found.clear();
            self.found_for.clear();
        }
    }

    pub fn go_to_first(&mut self, text: &str) {
        self.found_for.clear();
        self.type_text(text);
        self.is_destination = true;
    }

    /// The rider chose something else meanwhile.
    pub fn forget_destination(&mut self) {
        self.is_destination = false;
    }

    /// Whether a link still waits for its destination.
    pub fn has_destination(&self) -> bool {
        self.is_destination
    }

    /// True once if the text of a link led nowhere.
    pub fn take_lost_destination(&mut self) -> bool {
        let is_empty = self.found_for == self.text && self.found.is_empty();
        let is_lost = self.is_destination && (self.failed || is_empty);
        if is_lost {
            self.is_destination = false;
            self.type_text("");
        }
        is_lost
    }

    /// The destination of a shared link, once found.
    pub fn take_destination(&mut self) -> Option<Place> {
        let is_found = self.is_destination && self.found_for == self.text;
        let place = self.found.first().filter(|_| is_found).cloned()?;
        self.is_destination = false;
        self.type_text("");
        Some(place)
    }

    pub fn state(&self) -> SearchState<'_> {
        SearchState {
            text: &self.found_for,
            places: &self.found,
            searching: !self.failed && self.text != self.found_for,
            failed: self.failed,
        }
    }

    pub fn poll(&mut self, now_ms: u64, near: Option<LatLon>, lang: Lang) -> Option<Request> {
        if self.asked.is_some() || self.failed || self.text == self.found_for {
            return None;
        }
        let provider = self.turns.next(now_ms)?;
        // Without a position yet, the middle of Luxembourg is as good as any place.
        let near = near.unwrap_or(LatLon::new(49.75, 6.13));
        self.asked = Some((self.text.clone(), provider, self.is_destination));
        Some(if self.is_destination {
            provider.search(&self.text, near, lang)
        } else {
            provider.suggest(&self.text, near, lang)
        })
    }

    pub fn answered(&mut self, now_ms: u64, response: &Response) {
        let Some((text, provider, is_destination)) = self.asked.take() else {
            return;
        };
        let found = if is_destination {
            provider.found(response)
        } else {
            provider.suggestions(response)
        };
        match found {
            Ok(places) => {
                self.turns.succeeded(provider);
                (self.found, self.found_for) = (places, text);
            }
            Err(failure) => {
                self.turns.failed(provider, &failure, now_ms);
                self.failed = self.turns.next(now_ms).is_none();
            }
        }
    }
}
