//! Damage calculation: Smogon's calculator, run in an embedded QuickJS engine.
//!
//! The engine gets the calculator bundle and Duelnote's small host script and
//! nothing else: no files, network or timers. It runs on its own thread
//! ([`Calculator`]); [`Engine`] is the single-threaded core.

use std::{
    collections::BTreeMap,
    sync::mpsc::{self, Receiver, Sender},
    thread,
};

use rquickjs::{Context, Function, Runtime};
use serde::{Deserialize, Serialize};

/// Memory the calculator may use. A full load uses well under half of this.
const MEMORY_LIMIT: usize = 64 * 1024 * 1024;

const HOST: &str = include_str!("host.js");

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CalcError {
    #[error("the calculator could not start: {0}")]
    Load(String),
    #[error("the calculation failed: {0}")]
    Run(String),
    #[error("the calculator thread has stopped")]
    Stopped,
}

/// One side of a calculation. Spreads are Stat Points, keyed "hp", "atk",
/// "def", "spa", "spd", "spe".
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalcMon {
    pub species: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nature: Option<String>,
    pub sps: BTreeMap<String, u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ability: Option<String>,
    /// Stat stages, -6 to +6, keyed like `sps`.
    pub boosts: BTreeMap<String, i8>,
    /// "brn", "par", "psn", "tox", "slp", "frz", or empty.
    pub status: String,
    /// Current HP when only the percentage is known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hp_percent: Option<u8>,
    /// Current HP when known exactly.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hp: Option<u16>,
    /// Overridden typing (e.g. Protean / Libero), empty to use species defaults.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub types: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalcField {
    pub doubles: bool,
    /// "Sun", "Rain", "Sand", "Snow".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weather: Option<String>,
    /// "Electric", "Grassy", "Misty", "Psychic".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terrain: Option<String>,
    pub trick_room: bool,
    pub attacker_tailwind: bool,
    pub defender_tailwind: bool,
    pub helping_hand: bool,
    pub reflect: bool,
    pub light_screen: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalcRequest {
    pub attacker: CalcMon,
    pub defender: CalcMon,
    #[serde(rename = "move")]
    pub move_name: String,
    pub crit: bool,
    pub field: CalcField,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalcResult {
    /// Damage for each random roll, lowest first; one value for fixed damage.
    pub rolls: Vec<u16>,
    pub defender_hp: u16,
    pub defender_max_hp: u16,
    /// "56.3% chance to OHKO", or empty when the move does no damage.
    pub ko: String,
    /// The calculator's own one-line summary.
    pub desc: String,
    /// Each side's Speed stat before stages, items and field effects.
    #[serde(default)]
    pub attacker_speed: u16,
    /// The attacker's six stats, HP to Speed, before stages.
    #[serde(default)]
    pub attacker_stats: Vec<u16>,
    #[serde(default)]
    pub defender_speed: u16,
}

impl CalcResult {
    pub fn min(&self) -> u16 {
        self.rolls.iter().copied().min().unwrap_or(0)
    }

    pub fn max(&self) -> u16 {
        self.rolls.iter().copied().max().unwrap_or(0)
    }

    /// Damage as a percent of the defender's maximum HP, lowest and highest.
    pub fn percent(&self) -> (f32, f32) {
        let max_hp = f32::from(self.defender_max_hp.max(1));
        (
            f32::from(self.min()) * 100. / max_hp,
            f32::from(self.max()) * 100. / max_hp,
        )
    }
}

/// The calculator in one QuickJS context. Not `Send`: use [`Calculator`]
/// to call it from other threads.
pub struct Engine {
    _runtime: Runtime,
    context: Context,
}

impl Engine {
    /// Loads the calculator bundle (the script built by `tools/calc-bundle`).
    pub fn load(bundle: &str) -> Result<Self, CalcError> {
        let load = |e: rquickjs::Error| CalcError::Load(e.to_string());
        let runtime = Runtime::new().map_err(load)?;
        runtime.set_memory_limit(MEMORY_LIMIT);
        let context = Context::full(&runtime).map_err(load)?;
        context.with(|ctx| -> Result<(), CalcError> {
            for (name, source) in [("calculator bundle", bundle), ("host script", HOST)] {
                ctx.eval::<(), _>(source)
                    .map_err(|e| CalcError::Load(format!("{name}: {}", describe(&ctx, e))))?;
            }
            Ok(())
        })?;
        Ok(Engine {
            _runtime: runtime,
            context,
        })
    }

    pub fn calculate(&self, request: &CalcRequest) -> Result<CalcResult, CalcError> {
        let json = serde_json::to_string(request).map_err(|e| CalcError::Run(e.to_string()))?;
        let out = self.context.with(|ctx| -> Result<String, CalcError> {
            let run: Function = ctx
                .globals()
                .get("duelnoteCalc")
                .map_err(|e| CalcError::Run(e.to_string()))?;
            run.call((json,))
                .map_err(|e| CalcError::Run(describe(&ctx, e)))
        })?;
        serde_json::from_str(&out).map_err(|e| CalcError::Run(e.to_string()))
    }
}

/// The JavaScript exception's message, when there is one.
fn describe(ctx: &rquickjs::Ctx<'_>, error: rquickjs::Error) -> String {
    if error.is_exception() {
        let caught = ctx.catch();
        if let Some(message) = caught.as_exception().and_then(|e| e.message()) {
            return message;
        }
        return format!("{caught:?}");
    }
    error.to_string()
}

type Job = (Vec<CalcRequest>, Sender<Vec<Result<CalcResult, CalcError>>>);

/// The calculator on its own thread. Cheap to clone; every clone talks to
/// the same thread, which stops when the last clone is dropped.
#[derive(Clone)]
pub struct Calculator {
    jobs: Sender<Job>,
}

impl Calculator {
    /// Starts the thread and loads the bundle there.
    pub fn start(bundle: String) -> Result<Self, CalcError> {
        let (jobs, inbox) = mpsc::channel::<Job>();
        let (ready, started) = mpsc::channel();
        thread::Builder::new()
            .name("duelnote-calc".into())
            .spawn(move || serve(&bundle, &inbox, &ready))
            .map_err(|e| CalcError::Load(e.to_string()))?;
        started.recv().map_err(|_| CalcError::Stopped)??;
        Ok(Calculator { jobs })
    }

    /// Runs a batch of calculations, in order. Blocks until they are done.
    pub fn calculate_many(
        &self,
        requests: Vec<CalcRequest>,
    ) -> Result<Vec<Result<CalcResult, CalcError>>, CalcError> {
        let (reply, answer) = mpsc::channel();
        self.jobs
            .send((requests, reply))
            .map_err(|_| CalcError::Stopped)?;
        answer.recv().map_err(|_| CalcError::Stopped)
    }

    pub fn calculate(&self, request: CalcRequest) -> Result<CalcResult, CalcError> {
        self.calculate_many(vec![request])?
            .pop()
            .ok_or(CalcError::Stopped)?
    }
}

fn serve(bundle: &str, inbox: &Receiver<Job>, ready: &Sender<Result<(), CalcError>>) {
    let engine = match Engine::load(bundle) {
        Ok(engine) => {
            let _ = ready.send(Ok(()));
            engine
        }
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    for (requests, reply) in inbox {
        let results = requests.iter().map(|r| engine.calculate(r)).collect();
        let _ = reply.send(results);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The real bundle, built by `tools/calc-bundle/build.sh`. Tests that need
    /// it are skipped when it has not been built.
    fn bundle() -> Option<String> {
        let path = std::env::var("DUELNOTE_CALC_BUNDLE").unwrap_or_else(|_| {
            concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/calc/calc.js").into()
        });
        std::fs::read_to_string(path).ok()
    }

    fn sps(pairs: &[(&str, u16)]) -> BTreeMap<String, u16> {
        pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
    }

    fn garchomp_into_incineroar() -> CalcRequest {
        CalcRequest {
            attacker: CalcMon {
                species: "Garchomp".into(),
                nature: Some("Jolly".into()),
                sps: sps(&[("hp", 2), ("atk", 32), ("spe", 32)]),
                item: Some("Choice Scarf".into()),
                ..CalcMon::default()
            },
            defender: CalcMon {
                species: "Incineroar".into(),
                nature: Some("Careful".into()),
                sps: sps(&[("hp", 32), ("spd", 32)]),
                ..CalcMon::default()
            },
            move_name: "Earthquake".into(),
            crit: false,
            field: CalcField::default(),
        }
    }

    #[test]
    fn a_broken_bundle_is_reported() {
        let err = Engine::load("this is not javascript (").err().unwrap();
        assert!(matches!(err, CalcError::Load(m) if m.starts_with("calculator bundle")));
    }

    #[test]
    fn a_bundle_without_the_calculator_is_reported() {
        let engine = Engine::load("var x = 1;");
        assert!(matches!(engine, Err(CalcError::Load(m)) if m.starts_with("host script")));
    }

    #[test]
    fn calculates_with_the_real_bundle() {
        let Some(bundle) = bundle() else {
            eprintln!("skipped: no calculator bundle in target/calc");
            return;
        };
        let engine = Engine::load(&bundle).unwrap();
        let r = engine.calculate(&garchomp_into_incineroar()).unwrap();
        assert_eq!((r.min(), r.max(), r.defender_max_hp), (186, 222, 202));
        assert_eq!(r.rolls.len(), 16);
        assert!(r.ko.contains("OHKO"), "{}", r.ko);
        // Level 50: Jolly with full Speed points, and none with a neutral nature.
        assert_eq!((r.attacker_speed, r.defender_speed), (169, 80));

        // Spread move in doubles: 0.75 damage.
        let mut doubles = garchomp_into_incineroar();
        doubles.field.doubles = true;
        let d = engine.calculate(&doubles).unwrap();
        assert!(d.max() < r.max());

        let mut unknown = garchomp_into_incineroar();
        unknown.move_name = "Not A Move".into();
        assert_eq!(engine.calculate(&unknown).unwrap().max(), 0);
    }

    #[test]
    fn the_thread_answers_batches() {
        let Some(bundle) = bundle() else {
            eprintln!("skipped: no calculator bundle in target/calc");
            return;
        };
        let calc = Calculator::start(bundle).unwrap();
        let other = calc.clone();
        let started = std::time::Instant::now();
        let results = other
            .calculate_many(vec![garchomp_into_incineroar(); 200])
            .unwrap();
        let per_calc = started.elapsed().as_secs_f64() * 1e3 / 200.;
        assert!(
            results
                .iter()
                .all(|r| r.as_ref().is_ok_and(|r| r.max() == 222))
        );
        eprintln!("{per_calc:.2} ms a calculation");
    }
}
