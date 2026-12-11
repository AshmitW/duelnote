//! `--hud-icons`: checks how well the picture in each health box picks out
//! the battler, against the name printed beside it (the recordings have no
//! nicknames, so the name is the answer).

use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use duelnote_battle::names;
use duelnote_pipeline::{Output, Pipeline};
use duelnote_vision::{IconMatcher, IconRgba, Image, PixelRect, Profile, is_sure};

/// A health box: where its name and its picture are on the reference frame.
struct HudBox {
    theirs: bool,
    name: &'static str,
    icon: PixelRect,
}

const BOXES: [HudBox; 4] = [
    HudBox {
        theirs: true,
        name: "opp_name_right",
        icon: PixelRect {
            x: 2340,
            y: 20,
            width: 260,
            height: 200,
        },
    },
    HudBox {
        theirs: true,
        name: "opp_name_left",
        icon: PixelRect {
            x: 1890,
            y: 20,
            width: 260,
            height: 200,
        },
    },
    HudBox {
        theirs: false,
        name: "own_name_a",
        icon: PixelRect {
            x: 40,
            y: 1024,
            width: 260,
            height: 200,
        },
    },
    HudBox {
        theirs: false,
        name: "own_name_b",
        icon: PixelRect {
            x: 490,
            y: 1024,
            width: 260,
            height: 200,
        },
    },
];

#[derive(Default)]
struct Tally {
    right: u32,
    wrong: u32,
    unsure: u32,
    unsure_right: u32,
}

impl Tally {
    fn add(&mut self, ranked: &[duelnote_vision::IconMatch], truth: &str) {
        let Some(best) = ranked.first() else { return };
        let right =
            duelnote_vision::base_species(&best.name) == duelnote_vision::base_species(truth);
        if !is_sure(ranked) {
            self.unsure += 1;
            self.unsure_right += u32::from(right);
        } else if right {
            self.right += 1;
        } else {
            self.wrong += 1;
        }
    }

    fn line(&self, what: &str) -> String {
        let n = self.right + self.wrong + self.unsure;
        format!(
            "{what:<44} {n:>4} boxes: {:>4} sure and right, {:>3} sure and WRONG, {:>4} unsure ({} of those right)",
            self.right, self.wrong, self.unsure, self.unsure_right
        )
    }
}

pub struct HudIcons {
    cache: Vec<IconRgba>,
    profile: Profile,
    /// Their preview: crops (named by the recognised species) and species.
    crops: Vec<IconRgba>,
    theirs: Vec<String>,
    last: HashMap<&'static str, Duration>,
    by_crop: Tally,
    by_cache_six: Tally,
    own_all: Tally,
    misses: Vec<String>,
    all: Option<IconMatcher>,
}

fn to_icon(name: &str, image: &Image) -> IconRgba {
    IconRgba {
        name: name.to_string(),
        width: image.width,
        height: image.height,
        rgba: image
            .rgb
            .chunks(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
    }
}

impl HudIcons {
    pub fn new(cache_dir: &Path) -> Self {
        let mut cache: Vec<IconRgba> = std::fs::read_dir(cache_dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let path = e.path();
                let name = path.file_stem()?.to_string_lossy().to_string();
                IconRgba::from_png(&name, &std::fs::read(&path).ok()?)
            })
            .collect();
        cache.sort_by(|a, b| a.name.cmp(&b.name));
        HudIcons {
            cache,
            profile: Profile::phone(),
            crops: Vec::new(),
            theirs: Vec::new(),
            last: HashMap::new(),
            by_crop: Tally::default(),
            by_cache_six: Tally::default(),
            own_all: Tally::default(),
            misses: Vec::new(),
            all: None,
        }
    }

    pub fn frame(
        &mut self,
        time: Duration,
        image: &Image,
        pipeline: &mut Pipeline,
        out: &[Output],
    ) {
        for o in out {
            if let Output::Preview { slots, .. } = o {
                let names: Vec<Option<String>> = slots
                    .iter()
                    .map(|s| {
                        s.sure
                            .then(|| s.ranked.first().map(|m| m.name.clone()))
                            .flatten()
                    })
                    .collect();
                if names.iter().all(Option::is_some) {
                    self.theirs = names.into_iter().flatten().collect();
                    self.crops = (1..=self.theirs.len())
                        .filter_map(|k| {
                            let region = self.profile.region(&format!("opp_icon_{k}")).ok()?;
                            let rect = self.profile.rect(region, image.width, image.height);
                            Some(to_icon(&self.theirs[k - 1], &image.crop(rect)))
                        })
                        .collect();
                }
            }
        }
        for b in &BOXES {
            if self
                .last
                .get(b.name)
                .is_some_and(|t| time.saturating_sub(*t) < Duration::from_secs(2))
            {
                continue;
            }
            let read = pipeline.read_region(image, b.name);
            let truth = if b.theirs {
                let i = names::closest(&read, self.theirs.iter().map(String::as_str));
                i.map(|i| self.theirs[i].clone())
            } else {
                names::species(&read).map(|s| s.to_lowercase())
            };
            let Some(truth) = truth else { continue };
            self.last.insert(b.name, time);
            let slot = image.crop(b.icon);
            if b.theirs {
                if self.crops.len() == 6 {
                    let m = IconMatcher::new(&self.crops, &[150., 160., 170.], 0.5);
                    let ranked = m.rank(&slot, 6);
                    self.by_crop.add(&ranked, &truth);
                    if ranked
                        .first()
                        .is_some_and(|r| names::normalize(&r.name) != names::normalize(&truth))
                    {
                        self.misses.push(format!(
                            "{:>7.1}s {} crop picked {} (is {truth})",
                            time.as_secs_f64(),
                            b.name,
                            ranked[0].name
                        ));
                    }
                }
                let six: Vec<IconRgba> = self
                    .cache
                    .iter()
                    .filter(|c| self.theirs.contains(&c.name))
                    .cloned()
                    .collect();
                if six.len() == self.theirs.len() && !six.is_empty() {
                    let m = IconMatcher::new(&six, &[80., 95., 110., 125., 140.], 0.5);
                    self.by_cache_six.add(&m.rank(&slot, 6), &truth);
                }
            } else {
                let cache = &self.cache;
                let m = self.all.get_or_insert_with(|| {
                    IconMatcher::new(cache, &[80., 95., 110., 125., 140.], 0.5)
                });
                let ranked = m.rank(&slot, 5);
                self.own_all.add(&ranked, &truth);
            }
        }
    }

    pub fn summary(&self) -> String {
        let mut s = vec![
            self.by_crop
                .line("theirs, against this battle's preview crops"),
            self.by_cache_six
                .line("theirs, against downloaded pictures of the 6"),
            self.own_all.line("yours, against all downloaded pictures"),
        ];
        s.extend(self.misses.iter().take(15).cloned());
        s.join("\n")
    }
}
