//! A guided test of the dash, for what can only be learnt on the motorcycle.
//!
//! It tries every size of picture and everything the dash may draw by itself, asks the rider what
//! is really there, and turns the answers into settings.

use crate::lang::Lang;

/// Sizes in bytes and pictures in flight of the speed test.
const SIZES: [usize; 6] = [1200, 2000, 2600, 3500, 5500, 8000];
const IN_FLIGHT: [usize; 3] = [2, 1, 3];
const SPEED_STEP_MS: u64 = 4000;
/// The first pictures of a speed step still belong to the step before.
const SETTLE_MS: u64 = 700;
const LOOK_MS: u64 = 20_000;
const LOCKED_MS: u64 = 300_000;
/// The rider learns from the dash that it is over, with the phone still put away.
const FAREWELL_MS: u64 = 20_000;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Grid,
    Speed { in_flight: usize, size: usize },
    Spinner,
    Street,
    Limit,
    Turn { layout: u8 },
    Buttons,
    Lists,
    Locked,
}

/// What the test needs from the dash right now.
#[derive(Clone, Debug, PartialEq)]
pub struct Setup {
    pub grid: bool,
    pub in_flight: usize,
    pub size: usize,
    pub street: Option<&'static str>,
    pub limit_kmh: Option<u8>,
    pub guidance: Option<Vec<u8>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finding {
    NativeStreet(bool),
    NativeLimit(bool),
    /// The layout of the turn message the dash understood, if any.
    NativeTurns(Option<u8>),
    InFlight(u8),
}

struct Speed {
    in_flight: usize,
    size: usize,
    per_second: f32,
}

pub struct Trial {
    lang: Lang,
    steps: Vec<Step>,
    current: usize,
    started_ms: u64,
    /// A picture has arrived. Until then the first step waits for the rider to open the map.
    has_begun: bool,
    shown: u32,
    took_ms: u64,
    speeds: Vec<Speed>,
    pressed: (bool, bool),
    list_opened: bool,
    findings: Vec<Finding>,
    report: Vec<String>,
}

impl Trial {
    pub fn new(now_ms: u64, lang: Lang) -> Self {
        let mut steps = vec![Step::Grid];
        for in_flight in IN_FLIGHT {
            steps.extend(SIZES.map(|size| Step::Speed { in_flight, size }));
        }
        steps.extend([
            Step::Spinner,
            Step::Street,
            Step::Limit,
            Step::Turn { layout: 0 },
            Step::Turn { layout: 1 },
            Step::Turn { layout: 2 },
            Step::Buttons,
            Step::Lists,
            Step::Locked,
        ]);
        Self {
            lang,
            steps,
            current: 0,
            started_ms: now_ms,
            has_begun: false,
            shown: 0,
            took_ms: 0,
            speeds: vec![],
            pressed: (false, false),
            list_opened: false,
            findings: vec![],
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

    pub fn take_findings(&mut self) -> Vec<Finding> {
        std::mem::take(&mut self.findings)
    }

    pub fn remaining_ms(&self, now_ms: u64) -> u64 {
        self.step().map_or(0, |step| {
            (self.started_ms + step.duration_ms()).saturating_sub(now_ms)
        })
    }

    /// Whether the rider should answer yes or no.
    pub fn is_question(&self) -> bool {
        !matches!(
            self.step(),
            None | Some(Step::Speed { .. } | Step::Buttons | Step::Lists | Step::Locked)
        )
    }

    pub fn text(&self) -> String {
        let pick = |english: &str, spanish: &str| self.lang.pick(english, spanish).to_string();
        match self.step() {
            None => pick("Done. Share the log.", "Terminado. Comparte el registro."),
            Some(Step::Grid) => pick(
                "Can you read the numbers on all four edges?",
                "¿Se leen los números de los cuatro bordes?",
            ),
            Some(Step::Speed { in_flight, size }) => {
                let kb = format!("{:.1}", size as f32 / 1000.0);
                let comma = kb.replace('.', ",");
                self.lang.pick(
                    format!("Speed: {kb} KB, {in_flight} at a time. Just wait."),
                    format!("Velocidad: {comma} KB, {in_flight} a la vez. Espera."),
                )
            }
            Some(Step::Spinner) => pick(
                "Did a loading circle or a black screen appear?",
                "¿Ha salido un círculo de carga o la pantalla en negro?",
            ),
            Some(Step::Street) => pick(
                "Does the bottom bar say «Calle Ñandú»?",
                "¿Pone «Calle Ñandú» en la barra de abajo?",
            ),
            Some(Step::Limit) => pick(
                "Is there a 50 speed sign, drawn by the bike?",
                "¿Ves una señal de 50 dibujada por la moto?",
            ),
            Some(Step::Turn { layout }) => {
                let layout = layout + 1;
                self.lang.pick(
                    format!("Does the bike draw a right turn in 200 m? ({layout} of 3)"),
                    format!("¿Dibuja la moto un giro a la derecha a 200 m? ({layout} de 3)"),
                )
            }
            Some(Step::Buttons) => pick(
                "Press zoom in and zoom out on the handlebar, once each.",
                "Pulsa acercar y alejar en el manillar, una vez cada uno.",
            ),
            Some(Step::Lists) => pick(
                "Look for favourites in the bike's navigation menu and open them.",
                "Busca los favoritos en el menú de navegación de la moto y ábrelos.",
            ),
            Some(Step::Locked) => pick(
                "Lock the phone, put it away and wait for this to end.",
                "Bloquea el móvil, guárdalo y espera a que esto acabe.",
            ),
        }
    }

    pub fn setup(&self) -> Setup {
        let mut setup = Setup {
            grid: self.step() == Some(Step::Grid),
            in_flight: 2,
            size: 3000,
            street: None,
            limit_kmh: None,
            guidance: None,
        };
        match self.step() {
            Some(Step::Speed { in_flight, size }) => {
                (setup.in_flight, setup.size) = (in_flight, size)
            }
            Some(Step::Street) => setup.street = Some("Calle Ñandú"),
            Some(Step::Limit) => setup.limit_kmh = Some(50),
            Some(Step::Turn { layout }) => {
                setup.guidance = Some(turn_message(layout, 35, 200.0, "Calle Ñandú", 12_000.0, 14));
            }
            _ => {}
        }
        setup
    }

    pub fn picture_shown(&mut self, now_ms: u64, took_ms: u64) {
        self.has_begun = true;
        if now_ms >= self.started_ms + SETTLE_MS {
            self.shown += 1;
            self.took_ms += took_ms;
        }
    }

    pub fn list_opened(&mut self) {
        self.list_opened = true;
    }

    /// A press of the handlebar's zoom buttons. It also answers questions: in is yes, out is no.
    pub fn zoomed(&mut self, now_ms: u64, closer: bool) {
        if self.step() == Some(Step::Buttons) {
            if closer {
                self.pressed.0 = true;
            } else {
                self.pressed.1 = true;
            }
        } else {
            self.answer(now_ms, closer);
        }
    }

    pub fn answer(&mut self, now_ms: u64, yes: bool) {
        if self.is_question() {
            self.finish_step(now_ms, Some(yes));
        }
    }

    /// Moves on when the step's time is over.
    pub fn tick(&mut self, now_ms: u64) {
        if !self.has_begun && self.current == 0 {
            self.started_ms = now_ms;
        }
        let both_pressed = self.step() == Some(Step::Buttons) && self.pressed == (true, true);
        if !self.is_over() && (self.remaining_ms(now_ms) == 0 || both_pressed || self.list_opened) {
            self.finish_step(now_ms, None);
        }
    }

    fn step(&self) -> Option<Step> {
        self.steps.get(self.current).copied()
    }

    fn finish_step(&mut self, now_ms: u64, answer: Option<bool>) {
        let Some(step) = self.step() else {
            return;
        };
        let measured_ms = now_ms.saturating_sub(self.started_ms + SETTLE_MS).max(1);
        let per_second = self.shown as f32 * 1000.0 / measured_ms as f32;
        let took_ms = self.took_ms as f32 / self.shown.max(1) as f32;
        let reply = match answer {
            Some(true) => self.lang.pick("yes", "sí"),
            Some(false) => "no",
            None => self.lang.pick("no answer", "sin respuesta"),
        };
        let pick = |english: &str, spanish: &str| self.lang.pick(english, spanish).to_string();
        let line = match step {
            Step::Grid => pick("Edges readable: ", "Se leen los bordes: ") + reply,
            Step::Speed { in_flight, size } => {
                self.speeds.push(Speed {
                    in_flight,
                    size,
                    per_second,
                });
                pick("Pictures of ", "Imágenes de ")
                    + &format!("{size} B × {in_flight}: {per_second:.1}/s, {took_ms:.0} ms")
            }
            Step::Spinner => {
                // Without an answer, or without pictures to judge by, nothing is risked.
                let best = self.best_in_flight(answer != Some(false));
                if self.speeds.iter().any(|speed| speed.per_second > 0.0) {
                    self.findings.push(Finding::InFlight(best as u8));
                }
                pick("Loading circle: ", "Círculo de carga: ")
                    + reply
                    + &pick(
                        ". Best pictures at a time: ",
                        ". Mejor número de imágenes a la vez: ",
                    )
                    + &best.to_string()
            }
            Step::Street => {
                self.findings.extend(answer.map(Finding::NativeStreet));
                pick("Street written by the bike: ", "La moto escribe la calle: ") + reply
            }
            Step::Limit => {
                self.findings.extend(answer.map(Finding::NativeLimit));
                pick("Sign drawn by the bike: ", "La moto dibuja la señal: ") + reply
            }
            Step::Turn { layout } => {
                if answer == Some(true) {
                    self.findings.push(Finding::NativeTurns(Some(layout)));
                    self.steps
                        .retain(|other| !matches!(other, Step::Turn { layout: l } if *l > layout));
                } else if self.steps.get(self.current + 1) == Some(&Step::Buttons) {
                    self.findings.push(Finding::NativeTurns(None));
                }
                pick(
                    "Turn drawn by the bike, way ",
                    "La moto dibuja el giro, forma ",
                ) + &format!("{}: {reply}", layout + 1)
            }
            Step::Buttons => {
                let mark = |pressed| if pressed { "✓" } else { "✗" };
                pick("Handlebar: ", "Manillar: ")
                    + &format!("+ {}  − {}", mark(self.pressed.0), mark(self.pressed.1))
            }
            Step::Lists => {
                pick("Favourites from the bike: ", "Favoritos desde la moto: ")
                    + if self.list_opened { "✓" } else { "✗" }
            }
            Step::Locked => {
                pick("With the phone locked: ", "Con el móvil bloqueado: ")
                    + &format!("{per_second:.1}/s, {took_ms:.0} ms")
            }
        };
        self.report.push(format!("{}. {line}", self.current + 1));
        self.current += 1;
        self.started_ms = now_ms;
        (self.shown, self.took_ms, self.list_opened) = (0, 0, false);
    }

    /// Fastest at the sizes a moving map uses. More in flight has to pay for its delay.
    fn best_in_flight(&self, spinner: bool) -> usize {
        let rate = |in_flight: usize| {
            let usual = |s: &&Speed| s.in_flight == in_flight && (2000..=3500).contains(&s.size);
            let rates = self.speeds.iter().filter(usual).map(|s| s.per_second);
            rates.sum::<f32>() / 3.0
        };
        let two = if rate(2) > rate(1) * 1.1 { 2 } else { 1 };
        if !spinner && rate(3) > rate(two) * 1.15 {
            3
        } else {
            two
        }
    }
}

impl Step {
    fn duration_ms(self) -> u64 {
        match self {
            Self::Speed { .. } => SPEED_STEP_MS,
            Self::Locked => LOCKED_MS,
            _ => LOOK_MS,
        }
    }
}

/// The dash's own turn panel. Only the order of its fields is known, not their exact layout, so
/// the test offers the three likeliest ones.
pub fn turn_message(
    layout: u8,
    icon: u8,
    distance_m: f32,
    road: &str,
    remaining_m: f32,
    remaining_min: u16,
) -> Vec<u8> {
    let road = &road.as_bytes()[..road.floor_char_boundary(64)];
    let (near, near_unit) = scaled(distance_m);
    let (far, far_unit) = scaled(remaining_m);
    let lengths = [
        near_unit.len() as u8,
        road.len() as u8,
        far_unit.len() as u8,
    ];
    let mut message = vec![icon];
    message.extend_from_slice(&near.to_le_bytes());
    match layout {
        // Numbers first, then the lengths, then the texts.
        0 => {
            message.extend_from_slice(&far.to_le_bytes());
            message.extend_from_slice(&remaining_min.to_le_bytes());
            message.extend_from_slice(&lengths);
            message.push(0);
        }
        // As in the older turn message: lengths right after the first distance.
        1 => {
            message.extend_from_slice(&lengths[..2]);
            message.extend_from_slice(&far.to_le_bytes());
            message.push(lengths[2]);
            message.extend_from_slice(&remaining_min.to_le_bytes());
            message.push(0);
        }
        // The older message, with nothing after it.
        _ => {
            message.extend_from_slice(&lengths[..2]);
            message.extend_from_slice(near_unit.as_bytes());
            message.extend_from_slice(road);
            return message;
        }
    }
    message.extend_from_slice(near_unit.as_bytes());
    message.extend_from_slice(road);
    message.extend_from_slice(far_unit.as_bytes());
    message
}

fn scaled(metres: f32) -> (f32, &'static str) {
    if metres < 1000.0 {
        (metres, "m")
    } else {
        (metres / 1000.0, "km")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_answers_into_settings() {
        let mut trial = Trial::new(0, Lang::Es);
        let mut now = 0u64;
        while !trial.is_over() {
            now += 50;
            let setup = trial.setup();
            // Three in flight are no faster than two on this dash.
            if now.is_multiple_of(if setup.in_flight == 1 { 100 } else { 50 }) {
                trial.picture_shown(now, 80);
            }
            if trial.is_question() {
                trial.zoomed(now, setup.street.is_some());
            }
            trial.tick(now);
        }
        assert_eq!(
            trial.take_findings(),
            [
                Finding::InFlight(2),
                Finding::NativeStreet(true),
                Finding::NativeLimit(false),
                Finding::NativeTurns(None)
            ]
        );
        assert_eq!(trial.report().len(), trial.count());
    }
}
