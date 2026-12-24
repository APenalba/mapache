use crate::geo::LatLon;
use crate::http::{Request, Response};
use crate::lang::Lang;
use crate::route::Place;
use crate::service::{Provider, Subject, Turns};

/// A place with the name of a link, but this far from where the link points, is another one.
const SAME_PLACE_M: f64 = 30_000.0;

/// Places for a text that is still being typed, or for the name in a link.
#[derive(Default)]
pub struct Search {
    text: String,
    /// The text came from a link that did not say where the place is.
    link: Option<Link>,
    /// Suggestions are not enough: they gave no place, or the rider pressed "search".
    is_full: bool,
    /// Changes with the text. An answer to an older one comes too late.
    number: u32,
    asked: Option<(Provider, bool)>,
    found: Vec<Place>,
    found_for: String,
    failed: bool,
}

struct Link {
    /// What the map of the link showed.
    near: Option<LatLon>,
}

/// Where the name in a link led.
pub enum Led {
    To(Place),
    /// Only the rider can tell which one was meant.
    ToSeveral,
    Nowhere,
}

pub struct SearchState<'a> {
    pub text: &'a str,
    pub places: &'a [Place],
    pub searching: bool,
    pub failed: bool,
}

impl Search {
    pub fn type_text(&mut self, text: &str) {
        self.text = text.trim().into();
        self.number = self.number.wrapping_add(1);
        (self.asked, self.link) = (None, None);
        (self.is_full, self.failed) = (false, false);
        if self.text.is_empty() {
            self.found.clear();
            self.found_for.clear();
        }
    }

    pub fn submit(&mut self, text: &str) {
        self.type_text(text);
        self.is_full = !self.text.is_empty();
    }

    pub fn open_link(&mut self, text: &str, near: Option<LatLon>) {
        self.type_text("");
        self.type_text(text);
        self.link = Some(Link { near });
    }

    pub fn is_opening_link(&self) -> bool {
        self.link.is_some()
    }

    /// The rider chose something else meanwhile.
    pub fn forget_link(&mut self) {
        if self.is_opening_link() {
            self.type_text("");
        }
    }

    /// Once, when the name in a link has been looked up.
    pub fn take_link(&mut self) -> Option<Led> {
        let is_answered = self.failed || self.found_for == self.text;
        let link = self.link.take_if(|_| is_answered)?;
        let led = match self.found.first() {
            _ if self.failed => Led::Nowhere,
            None => Led::Nowhere,
            Some(place) => {
                let is_there = |near: LatLon| near.distance_to(place.position) < SAME_PLACE_M;
                if link.near.is_some_and(is_there) {
                    Led::To(place.clone())
                } else {
                    return Some(Led::ToSeveral);
                }
            }
        };
        self.type_text("");
        Some(led)
    }

    pub fn number(&self) -> u32 {
        self.number
    }

    pub fn state(&self) -> SearchState<'_> {
        SearchState {
            text: &self.found_for,
            places: &self.found,
            searching: !self.failed && self.is_waiting(),
            failed: self.failed,
        }
    }

    fn is_waiting(&self) -> bool {
        self.is_full || self.text != self.found_for
    }

    pub fn poll(
        &mut self,
        now_ms: u64,
        near: Option<LatLon>,
        lang: Lang,
        turns: &Turns,
    ) -> Option<Request> {
        if self.asked.is_some() || self.failed || !self.is_waiting() {
            return None;
        }
        let provider = turns.next(Subject::Places, now_ms)?;
        let near = self.link.as_ref().and_then(|link| link.near).or(near);
        if self.is_opening_link() {
            near?;
        }
        // Suggestions need a place to look around.
        let centre = near.filter(|_| !self.is_full && !self.is_opening_link());
        self.asked = Some((provider, centre.is_none()));
        Some(match centre {
            Some(centre) => provider.suggest(&self.text, centre, lang),
            None => provider.search(&self.text, near, lang),
        })
    }

    pub fn answered(&mut self, now_ms: u64, response: &Response, turns: &mut Turns) {
        let Some((provider, is_full)) = self.asked.take() else {
            return;
        };
        let found = if is_full {
            provider.found(response)
        } else {
            provider.suggestions(response)
        };
        match found {
            Ok(places) => {
                turns.succeeded(Subject::Places, provider);
                self.is_full = !is_full && places.is_empty();
                if !self.is_full {
                    (self.found, self.found_for) = (places, self.text.clone());
                }
            }
            Err(failure) => {
                turns.failed(Subject::Places, provider, &failure, now_ms);
                self.failed = turns.next(Subject::Places, now_ms).is_none();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_without_a_place_and_the_search_key_ask_for_a_full_search() {
        let near = Some(LatLon::new(49.6, 0.13));
        let nothing = Response {
            status: 200,
            body: b")]}'\n[[\"\",[]]]".into(),
            ..Response::default()
        };
        let mut turns = Turns::default();
        let mut search = Search::default();
        search.type_text("fuel");
        let request = search.poll(0, near, Lang::En, &turns).unwrap();
        assert!(request.url.contains("suggest=p"));
        search.answered(0, &nothing, &mut turns);
        let request = search.poll(0, near, Lang::En, &turns).unwrap();
        assert!(!request.url.contains("suggest=p"));
        search.answered(0, &nothing, &mut turns);
        assert!(!search.state().searching);
        assert!(search.poll(0, near, Lang::En, &turns).is_none());

        search.submit("fuel");
        let request = search.poll(0, near, Lang::En, &turns).unwrap();
        assert!(!request.url.contains("suggest=p"));
    }
}
