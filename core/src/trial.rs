//! A guided test of the dash, for what can only be learnt on the motorcycle: what it covers of the
//! picture, and which of its messages its own turn view draws.
//!
//! Each thing it tries carries its own number, so that the rider reads on the dash which one works.

use crate::lang::Lang;
use crate::link::{Guidance, ListedTurn, turn_icon};
use crate::route::Turn;

const LOOK_MS: u64 = 60_000;
const FIND_VIEW_MS: u64 = 120_000;
const ICON_MS: u64 = 2500;
/// Every turn picture for the traffic of the right-hand side.
const ICONS: [u8; 29] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 32, 33, 34,
    35, 36, 37,
];
/// The rider learns from the dash that it is over.
const FAREWELL_MS: u64 = 20_000;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    /// A still grid under everything the dash draws over a map.
    Grid,
    /// The picture mode that leaves room for a turn panel on the sister model of this dash.
    Panel,
    OpenTurns,
    Turns {
        number: u8,
        attempt: Attempt,
    },
    /// The dash's own notice of a camera.
    Alert,
    Icons,
    OpenMap,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Attempt {
    /// What the dash's own app sends.
    Everything,
    /// Tells which of the two the dash draws.
    WithoutList,
    /// Everything, after introducing ourselves again. Only when nothing appeared before.
    Again,
}

/// What the test needs from the dash right now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Setup {
    pub grid: bool,
    pub panel: bool,
    /// Tell the dash everything from the start.
    pub again: bool,
    pub street: &'static str,
    pub limit_kmh: Option<u8>,
    pub turns: Vec<ListedTurn>,
    pub guidance: Option<Guidance>,
    pub alert: Option<&'static str>,
}

pub struct Trial {
    lang: Lang,
    steps: Vec<Step>,
    current: usize,
    started_ms: u64,
    /// A picture has arrived. Until then the first step waits for the rider to open the map.
    has_begun: bool,
    is_map_shown: bool,
    report: Vec<String>,
}

impl Trial {
    pub fn new(now_ms: u64, lang: Lang) -> Self {
        let turns = |number, attempt| Step::Turns { number, attempt };
        Self {
            lang,
            steps: vec![
                Step::Grid,
                Step::Panel,
                Step::OpenTurns,
                turns(1, Attempt::Everything),
                turns(2, Attempt::WithoutList),
                turns(3, Attempt::Again),
                Step::Alert,
                Step::Icons,
                Step::OpenMap,
            ],
            current: 0,
            started_ms: now_ms,
            has_begun: false,
            is_map_shown: true,
            report: vec![],
        }
    }

    pub fn is_over(&self) -> bool {
        self.current >= self.steps.len()
    }

    /// The map comes back a little after the end.
    pub fn is_on_dash(&self, now_ms: u64) -> bool {
        !self.is_over() || now_ms < self.started_ms + FAREWELL_MS
    }

    /// Counted from 1.
    pub fn number(&self) -> usize {
        (self.current + 1).min(self.steps.len())
    }

    pub fn count(&self) -> usize {
        self.steps.len()
    }

    pub fn report(&self) -> &[String] {
        &self.report
    }

    pub fn remaining_ms(&self, now_ms: u64) -> u64 {
        self.step().map_or(0, |step| {
            (self.started_ms + step.duration_ms()).saturating_sub(now_ms)
        })
    }

    /// Whether the rider should answer yes or no.
    pub fn is_question(&self) -> bool {
        matches!(
            self.step(),
            Some(Step::Grid | Step::Panel | Step::Turns { .. } | Step::Alert)
        )
    }

    pub fn text(&self) -> String {
        let pick = |english: &str, spanish: &str| self.lang.pick(english, spanish).to_string();
        match self.step() {
            None => pick("Done. Share the log.", "Terminado. Comparte el registro."),
            Some(Step::Grid) => pick(
                "Take a photo of the dash. Can you read the numbers along the edges?",
                "Haz una foto a la pantalla. ¿Se leen los números de los bordes?",
            ),
            Some(Step::Panel) => pick(
                "Did the bike add a turn of its own beside or over the picture?",
                "¿Ha puesto la moto un giro suyo al lado o encima de la imagen?",
            ),
            Some(Step::OpenTurns) => pick(
                "Change the bike to its view with turns only.",
                "Cambia la moto a su vista de solo giros.",
            ),
            Some(Step::Turns { number, .. }) => self.lang.pick(
                format!(
                    "Test {number}. Do you see a right turn at {}, «Test {number}»?",
                    distance(number)
                ),
                format!(
                    "Prueba {number}. ¿Ves un giro a la derecha a {}, «Prueba {number}»?",
                    distance(number)
                ),
            ),
            Some(Step::Alert) => pick(
                "Does the bike warn of a camera?",
                "¿Avisa la moto de un radar?",
            ),
            Some(Step::Icons) => pick(
                "Film the dash: it goes through all its arrows, each with its number.",
                "Graba en vídeo la pantalla: pasa por todas sus flechas, cada una con su número.",
            ),
            Some(Step::OpenMap) => pick(
                "Change the bike back to the map.",
                "Vuelve a poner el mapa en la moto.",
            ),
        }
    }

    pub fn setup(&self, now_ms: u64) -> Setup {
        let label = |number: u8| {
            self.lang
                .pick(format!("Test {number}"), format!("Prueba {number}"))
        };
        let right = turn_icon(Turn::Right);
        match self.step() {
            Some(Step::Grid) => Setup {
                grid: true,
                street: "Calle Ñandú",
                limit_kmh: Some(50),
                ..self.turn(right, label(0), 100.0)
            },
            Some(Step::Panel) => Setup {
                panel: true,
                ..self.turn(right, label(0), 100.0)
            },
            Some(Step::OpenTurns) => self.turn(right, label(1), 110.0),
            Some(Step::Turns { number, attempt }) => {
                let metres = 100.0 + 10.0 * f64::from(number);
                let mut setup = self.turn(right, label(number), metres);
                match attempt {
                    Attempt::Everything => {}
                    Attempt::WithoutList => setup.turns.clear(),
                    Attempt::Again => setup.again = true,
                }
                setup
            }
            Some(Step::Alert) => Setup {
                alert: Some("Radar 50"),
                ..self.turn(right, label(4), 140.0)
            },
            Some(Step::Icons) => {
                let icon = ICONS[self.icon_index(now_ms)];
                let text = self
                    .lang
                    .pick(format!("Arrow {icon}"), format!("Flecha {icon}"));
                self.turn(icon, text, 100.0)
            }
            Some(Step::OpenMap) | None => Setup::default(),
        }
    }

    fn icon_index(&self, now_ms: u64) -> usize {
        let elapsed_ms = now_ms.saturating_sub(self.started_ms);
        ((elapsed_ms / ICON_MS) as usize).min(ICONS.len() - 1)
    }

    fn turn(&self, icon: u8, text: String, metres: f64) -> Setup {
        let listed_turn = ListedTurn {
            icon,
            text: text.clone(),
            leg_m: metres,
        };
        let guidance = Guidance {
            icon,
            distance_m: metres,
            road: text,
            remaining_m: 12_000.0,
            remaining_min: 14,
            arrival: Some((12, 34)),
            index: 0,
        };
        Setup {
            turns: vec![listed_turn; 3],
            guidance: Some(guidance),
            ..Setup::default()
        }
    }

    pub fn picture_shown(&mut self) {
        self.has_begun = true;
    }

    /// The rider changed what the dash shows.
    pub fn view_changed(&mut self, now_ms: u64, is_map_shown: bool) {
        self.is_map_shown = is_map_shown;
        self.tick(now_ms);
    }

    pub fn answer(&mut self, now_ms: u64, yes: bool) {
        if self.is_question() {
            self.finish_step(now_ms, Some(yes));
        }
    }

    /// Moves on when the step's time is over or the rider did what it asks for.
    pub fn tick(&mut self, now_ms: u64) {
        if !self.has_begun && self.current == 0 {
            self.started_ms = now_ms;
        }
        let is_done = match self.step() {
            None => return,
            Some(Step::OpenTurns) => !self.is_map_shown,
            Some(Step::OpenMap) => self.is_map_shown,
            _ => false,
        };
        if is_done || self.remaining_ms(now_ms) == 0 {
            self.finish_step(now_ms, is_done.then_some(true));
        }
    }

    fn step(&self) -> Option<Step> {
        self.steps.get(self.current).copied()
    }

    fn finish_step(&mut self, now_ms: u64, answer: Option<bool>) {
        let Some(step) = self.step() else {
            return;
        };
        let pick = |english: &str, spanish: &str| self.lang.pick(english, spanish).to_string();
        let what = match step {
            Step::Grid => pick("Edges readable", "Se leen los bordes"),
            Step::Panel => pick("Turn over the map", "Giro sobre el mapa"),
            Step::OpenTurns => pick("View with turns only", "Vista de solo giros"),
            Step::Turns { attempt, .. } => match attempt {
                Attempt::Everything => pick("Next turn and list", "Próximo giro y lista"),
                Attempt::WithoutList => pick("Next turn alone", "Solo el próximo giro"),
                Attempt::Again => pick("From the start again", "Otra vez desde el principio"),
            },
            Step::Alert => pick("Notice of a camera", "Aviso de radar"),
            Step::Icons => pick("Arrows shown", "Flechas enseñadas"),
            Step::OpenMap => pick("Back to the map", "Vuelta al mapa"),
        };
        let reply = match answer {
            _ if step == Step::Icons => "✓",
            Some(true) => self.lang.pick("yes", "sí"),
            Some(false) => "no",
            None => self.lang.pick("no answer", "sin respuesta"),
        };
        self.report
            .push(format!("{}. {what}: {reply}", self.current + 1));
        self.current += 1;
        if matches!(step, Step::Turns { .. }) && answer == Some(true) {
            let left = self.steps.split_off(self.current);
            let left = left.into_iter().filter(|step| !step.is_last_attempt());
            self.steps.extend(left);
        }
        self.started_ms = now_ms;
    }
}

impl Step {
    fn is_last_attempt(self) -> bool {
        let Self::Turns { attempt, .. } = self else {
            return false;
        };
        attempt == Attempt::Again
    }

    fn duration_ms(self) -> u64 {
        match self {
            Self::Icons => ICON_MS * ICONS.len() as u64,
            Self::OpenTurns | Self::OpenMap => FIND_VIEW_MS,
            _ => LOOK_MS,
        }
    }
}

fn distance(number: u8) -> String {
    format!("{} m", 100 + 10 * u16::from(number))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_rider_from_the_map_to_the_turns_and_back() {
        let mut trial = Trial::new(0, Lang::Es);
        trial.tick(500_000);
        assert_eq!(trial.number(), 1, "waits for the map");
        trial.picture_shown();
        trial.answer(500_000, true);
        assert!(trial.setup(500_000).panel);
        trial.answer(501_000, false);
        trial.answer(501_000, true);
        trial.view_changed(502_000, false);
        for number in 1..=2 {
            assert!(trial.text().contains(&format!("Prueba {number}")));
            assert_eq!(trial.setup(502_000).turns.is_empty(), number == 2);
            trial.answer(502_000, number == 1);
        }
        assert!(trial.setup(502_000).alert.is_some());
        trial.answer(502_000, false);
        assert_ne!(trial.setup(502_000), trial.setup(505_000));
        trial.tick(502_000 + ICON_MS * 29);
        trial.view_changed(580_000, true);
        assert!(trial.is_over());
        assert_eq!(trial.report().len(), trial.count());
        assert_eq!(trial.report()[3], "4. Próximo giro y lista: sí");
    }

    #[test]
    fn the_last_attempt_only_comes_when_nothing_worked() {
        let mut trial = Trial::new(0, Lang::En);
        trial.picture_shown();
        trial.answer(0, true);
        trial.answer(0, true);
        trial.view_changed(0, false);
        trial.answer(0, false);
        trial.answer(0, false);
        assert!(trial.setup(0).again);
        trial.answer(0, true);
        assert!(trial.setup(0).alert.is_some(), "nothing is skipped");
        assert_eq!(trial.count(), 9);
    }
}
