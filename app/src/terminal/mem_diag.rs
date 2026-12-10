//! Opt-in per-pane memory accounting (`WARP_MEM_DIAG=1`).
//!
//! Every five minutes, and as soon as a pane closes, one line per pane goes
//! to `%LOCALAPPDATA%\warp\WarpOss\data\mem-r10.log`. Figures come from
//! lengths and capacities only, never from walking stored rows, so a tick
//! costs microseconds per pane. With the variable unset nothing is
//! registered and no thread starts.

use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use parking_lot::{FairMutex, Mutex};
use warp_terminal::model::grid::grid_handler::GridMemDiag;

use crate::terminal::model::TerminalModel;

const ENV_VAR: &str = "WARP_MEM_DIAG";
const POLL_INTERVAL: Duration = Duration::from_secs(10);
const SNAPSHOT_EVERY_POLLS: u32 = 30;
const LOCK_TIMEOUT: Duration = Duration::from_millis(50);

/// Memory figures for one pane, summed over its blocks and alt screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaneMemDiag {
    pub blocks: usize,
    /// Output grids only: what the commands printed.
    pub output: GridMemDiag,
    /// Every grid of every block plus the alt screen.
    pub all_grids: GridMemDiag,
    pub images: usize,
}

impl PaneMemDiag {
    /// Folds per-block `(output grid, other grids)` figures into pane totals.
    pub fn from_grids(
        blocks: impl IntoIterator<Item = (GridMemDiag, GridMemDiag)>,
        alt_screen: GridMemDiag,
        images: usize,
    ) -> Self {
        let mut pane = PaneMemDiag {
            images,
            ..Default::default()
        };
        for (output, others) in blocks {
            pane.blocks += 1;
            pane.output += output;
            pane.all_grids += output;
            pane.all_grids += others;
        }
        pane.all_grids += alt_screen;
        pane
    }

    pub fn total_bytes(&self) -> usize {
        self.all_grids.scrollback_bytes
            + self.all_grids.active_grid_bytes
            + self.all_grids.hyperlink_bytes
    }
}

/// Formats one log line. `kind` is `tick` or `closed`.
pub fn format_line(
    unix_secs: u64,
    kind: &str,
    pane_id: u64,
    pane: &PaneMemDiag,
    private_bytes: u64,
    micros: u128,
) -> String {
    format!(
        "{unix_secs} {kind} pane={pane_id} blocks={} rows={} output_rows={} output_bytes={} \
         scrollback_bytes={} active_grid_bytes={} hyperlink_bytes={} secrets={} images={} \
         pane_total_bytes={} private_bytes={private_bytes} us={micros}",
        pane.blocks,
        pane.all_grids.rows,
        pane.output.rows,
        pane.output.scrollback_bytes + pane.output.active_grid_bytes,
        pane.all_grids.scrollback_bytes,
        pane.all_grids.active_grid_bytes,
        pane.all_grids.hyperlink_bytes,
        pane.all_grids.secrets,
        pane.images,
        pane.total_bytes(),
    )
}

fn measure(model: &TerminalModel) -> PaneMemDiag {
    let blocks = model.block_list().blocks().iter().map(|block| {
        let output = block.output_grid().grid_handler().mem_diag();
        let mut others = block.prompt_grid().grid_handler().mem_diag();
        others += block.rprompt_grid().grid_handler().mem_diag();
        others += block.prompt_and_command_grid().grid_handler().mem_diag();
        (output, others)
    });
    PaneMemDiag::from_grids(
        blocks,
        model.alt_screen().grid_handler().mem_diag(),
        model.image_id_to_metadata.len(),
    )
}

struct Pane {
    id: u64,
    model: Weak<FairMutex<TerminalModel>>,
    last: Option<PaneMemDiag>,
}

struct Registry {
    next_id: u64,
    panes: Vec<Pane>,
}

fn registry() -> Option<&'static Mutex<Registry>> {
    static REGISTRY: OnceLock<Option<Mutex<Registry>>> = OnceLock::new();
    REGISTRY
        .get_or_init(|| {
            if std::env::var(ENV_VAR).as_deref() != Ok("1") {
                return None;
            }
            let spawned = std::thread::Builder::new()
                .name("warp-mem-diag".into())
                .spawn(run);
            if let Err(e) = spawned {
                log::warn!("mem diag thread failed to start: {e}");
                return None;
            }
            Some(Mutex::new(Registry {
                next_id: 1,
                panes: Vec::new(),
            }))
        })
        .as_ref()
}

/// Registers a pane's model. A no-op unless `WARP_MEM_DIAG=1`.
pub fn register(model: &Arc<FairMutex<TerminalModel>>) {
    let Some(registry) = registry() else {
        return;
    };
    let mut registry = registry.lock();
    let id = registry.next_id;
    registry.next_id += 1;
    registry.panes.push(Pane {
        id,
        model: Arc::downgrade(model),
        last: None,
    });
}

fn log_path() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(
        PathBuf::from(base)
            .join("warp")
            .join("WarpOss")
            .join("data")
            .join("mem-r10.log"),
    )
}

fn unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn run() {
    let mut polls: u32 = 0;
    loop {
        std::thread::sleep(POLL_INTERVAL);
        polls += 1;
        let snapshot = polls % SNAPSHOT_EVERY_POLLS == 1;
        let lines = poll(snapshot);
        if lines.is_empty() {
            continue;
        }
        let Some(path) = log_path() else { continue };
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
            for line in lines {
                let _ = writeln!(file, "{line}");
            }
        }
    }
}

fn poll(snapshot: bool) -> Vec<String> {
    let Some(registry) = registry() else {
        return Vec::new();
    };
    // Take the models out so no pane lock is taken under the registry lock.
    let panes: Vec<(u64, Option<Arc<FairMutex<TerminalModel>>>, Option<PaneMemDiag>)> = {
        let mut registry = registry.lock();
        let taken = registry
            .panes
            .iter()
            .map(|p| (p.id, p.model.upgrade(), p.last))
            .collect();
        registry.panes.retain(|p| p.model.strong_count() > 0);
        taken
    };
    let private_bytes = crate::system::memory_footprint_bytes();
    let now = unix_secs();
    let mut lines = Vec::new();
    let mut measured = Vec::new();
    for (id, model, last) in panes {
        match model {
            None => {
                let pane = last.unwrap_or_default();
                lines.push(format_line(now, "closed", id, &pane, private_bytes, 0));
            }
            Some(model) if snapshot => {
                let started = Instant::now();
                let Some(guard) = model.try_lock_for(LOCK_TIMEOUT) else {
                    lines.push(format!("{now} busy pane={id}"));
                    continue;
                };
                let pane = measure(&guard);
                drop(guard);
                let micros = started.elapsed().as_micros();
                lines.push(format_line(now, "tick", id, &pane, private_bytes, micros));
                measured.push((id, pane));
            }
            Some(_) => {}
        }
    }
    if !measured.is_empty() {
        let mut registry = registry.lock();
        for pane in registry.panes.iter_mut() {
            if let Some((_, diag)) = measured.iter().find(|(id, _)| *id == pane.id) {
                pane.last = Some(*diag);
            }
        }
        let total: usize = measured.iter().map(|(_, d)| d.total_bytes()).sum();
        lines.push(format!(
            "{now} process panes={} panes_total_bytes={total} private_bytes={private_bytes}",
            measured.len()
        ));
    }
    lines
}

#[cfg(test)]
#[path = "mem_diag_tests.rs"]
mod tests;
