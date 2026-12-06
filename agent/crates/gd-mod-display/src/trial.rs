//! Trying a monitor layout: it goes back by itself unless someone keeps it.
//!
//! Whatever happens to the deck, GNOME or the agent, a layout nobody kept must
//! not stay. So a change that has begun runs to its end in a task of its own
//! (the router drops a call when its deck disconnects), the countdown only
//! stops once GNOME has really kept or undone the layout, and going back is
//! tried more than once.

use std::sync::Arc;
use std::time::Duration;

use gd_core::RpcError;
use tokio::sync::{Mutex, OwnedMutexGuard};
use tokio_util::sync::CancellationToken;

use crate::layout::{self, ApplyLogical, DisplayConfig, ReqLogical, State};

/// How long to keep trying to go back. The agent waits a little longer than
/// this when it stops (glassdeckd's main.rs).
const GO_BACK_FOR: Duration = Duration::from_secs(4);
const RETRY: Duration = Duration::from_millis(300);
/// GNOME normally answers a change in well under a second.
const ANSWER: Duration = Duration::from_secs(4);

struct Pending {
    dc: Arc<DisplayConfig>,
    device: String,
    prev: Vec<ApplyLogical>,
    new: Vec<ApplyLogical>,
    /// Kept or undone: the countdown is over.
    done: CancellationToken,
}

#[derive(Default)]
pub struct Slot {
    pending: Option<Pending>,
    stopping: bool,
}

/// At most one trial. The lock is held through every change, so they never
/// overlap and whoever waits for it sees the finished result.
#[derive(Default)]
pub struct Trials(Arc<Mutex<Slot>>);

/// Runs `f` to its end even if the caller is dropped.
async fn to_the_end<T: Send + 'static>(
    f: impl Future<Output = Result<T, RpcError>> + Send + 'static,
) -> Result<T, RpcError> {
    tokio::spawn(f).await.unwrap_or_else(|e| Err(RpcError::backend(format!("The layout change broke off: {e}"))))
}

async fn apply(dc: &DisplayConfig, l: &[ApplyLogical], persistent: bool) -> Result<(), String> {
    tokio::time::timeout(ANSWER, dc.apply(l, persistent)).await.unwrap_or_else(|_| Err("GNOME didn't answer.".into()))
}

/// Puts `prev` back, trying again for a while if GNOME refuses (its monitors
/// may have changed between the question and the order).
async fn go_back(dc: &DisplayConfig, prev: &[ApplyLogical]) -> Result<(), String> {
    let mut why = "GNOME didn't answer.".to_string();
    let tries = async {
        loop {
            match dc.state().await {
                Ok(st) if layout::same_layout(&st, prev) => return,
                Ok(_) => match dc.apply(prev, false).await {
                    Ok(()) => return,
                    Err(e) => why = e,
                },
                Err(e) => why = e.to_string(),
            }
            tokio::time::sleep(RETRY).await;
        }
    };
    let r = tokio::time::timeout(GO_BACK_FOR, tries).await;
    r.map_err(|_| {
        tracing::warn!(%why, "couldn't put the monitor layout back");
        format!("The layout didn't change back. {why}")
    })
}

impl Trials {
    /// Whether a layout is on trial. Waits for a change that's under way.
    pub async fn pending(&self) -> bool {
        self.0.lock().await.pending.is_some()
    }

    /// Keeps trials from starting while the guard lives. An error during one.
    pub async fn hold_off(&self) -> Result<OwnedMutexGuard<Slot>, RpcError> {
        let slot = self.0.clone().lock_owned().await;
        match slot.pending {
            Some(_) => Err(RpcError::backend("Keep or undo the layout change first.")),
            None => Ok(slot),
        }
    }

    /// Applies the layout `want` makes from the PC's monitors, until it's kept
    /// or `REVERT_AFTER` is over. `extra`: whether an Extra Display is open,
    /// even one GNOME doesn't list yet.
    pub async fn start(
        &self,
        dc: DisplayConfig,
        device: String,
        extra: impl Fn() -> bool + Send + 'static,
        want: impl FnOnce(&State) -> Result<Vec<ReqLogical>, String> + Send + 'static,
    ) -> Result<(), RpcError> {
        let shared = self.0.clone();
        to_the_end(async move {
            let mut slot = shared.clone().lock_owned().await;
            if slot.stopping {
                return Err(RpcError::backend("GlassDeck is stopping on this PC."));
            }
            if slot.pending.is_some() {
                return Err(RpcError::invalid_params("/", "Keep or undo the last layout change first."));
            }
            let st = dc.state().await.map_err(|e| RpcError::backend(e.to_string()))?;
            // these layouts leave virtual monitors out, so going back couldn't
            // bring one back, and closing it later would undo what was kept
            if extra() || layout::has_virtual(&st) {
                return Err(RpcError::backend("Close Extra Display or remote desktop first, then change the layout."));
            }
            let req = want(&st).map_err(|e| RpcError::invalid_params("/logical", e))?;
            let new = layout::validate(&st, &req).map_err(|e| RpcError::invalid_params("/logical", e))?;
            let prev = layout::current_layout(&st);
            if let Err(e) = apply(&dc, &new, false).await {
                // refused: nothing changed. No answer: it may have
                return Err(RpcError::backend(match go_back(&dc, &prev).await {
                    Ok(()) => e,
                    Err(stuck) => format!("{e} {stuck}"),
                }));
            }
            let done = CancellationToken::new();
            tracing::info!(%device, "monitor layout changed for a trial");
            slot.pending = Some(Pending { dc: Arc::new(dc), device, prev, new, done: done.clone() });
            tokio::spawn(countdown(shared, done));
            Ok(())
        })
        .await
    }

    /// `keep`: make the trial layout permanent. Otherwise go back now. If
    /// GNOME refuses, the trial and its countdown go on.
    pub async fn settle(&self, device: String, keep: bool) -> Result<(), RpcError> {
        let shared = self.0.clone();
        to_the_end(async move {
            let mut slot = shared.lock_owned().await;
            let p = match &slot.pending {
                Some(p) if p.device == device => p,
                Some(_) => return Err(RpcError::not_found("Another deck is trying a layout.")),
                None => {
                    return Err(RpcError::not_found(
                        "There's no layout change waiting. It may have been undone already.",
                    ));
                }
            };
            let r = if keep { apply(&p.dc, &p.new, true).await } else { go_back(&p.dc, &p.prev).await };
            r.map_err(RpcError::backend)?;
            p.done.cancel();
            slot.pending = None;
            tracing::info!(%device, keep, "monitor layout settled");
            Ok(())
        })
        .await
    }

    /// The agent is stopping, and the countdown with it: go back now.
    pub async fn stop(&self) {
        let mut slot = self.0.lock().await;
        slot.stopping = true;
        if let Some(p) = slot.pending.take() {
            p.done.cancel();
            if go_back(&p.dc, &p.prev).await.is_ok() {
                tracing::info!("monitor layout not kept before stopping: reverted");
            }
        }
    }
}

/// Nobody confirmed in time (or the deck went away): put the old layout back.
async fn countdown(shared: Arc<Mutex<Slot>>, done: CancellationToken) {
    tokio::select! {
        () = done.cancelled() => return,
        () = tokio::time::sleep(layout::REVERT_AFTER) => {}
    }
    let mut slot = shared.lock().await;
    if done.is_cancelled() {
        return; // settled while this waited; what's pending now is another trial
    }
    if let Some(p) = slot.pending.take()
        && go_back(&p.dc, &p.prev).await.is_ok()
    {
        tracing::info!("monitor layout not kept: reverted");
    }
}
