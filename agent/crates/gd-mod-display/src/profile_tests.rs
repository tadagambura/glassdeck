//! Saved layouts, through the module's own calls on the fake PC of
//! trial_tests.rs.
#![allow(clippy::unwrap_used)]

use super::trial_tests::{BOTH, Pc, Screen, desk, flat, pc, time_runs_out};
use super::*;

/// Saves the desk as "Desk", then arranges the screens flat.
async fn saved_then_flat(pc: &Pc) {
    pc.call("save_profile", json!({ "name": " Desk " })).await.unwrap();
    pc.set(flat());
}

/// The same trial as `arrange`, which has the rest of its tests.
#[tokio::test]
async fn switching_goes_back_by_itself_unless_kept() {
    let Some(pc) = pc().await else { return };
    saved_then_flat(&pc).await;
    let name = json!({ "name": "desk" });
    let r = pc.call("profiles", json!({})).await.unwrap();
    assert_eq!(r["profiles"], json!([{ "name": "Desk", "current": false, "missing": [] }]));

    assert_eq!(pc.call("apply_profile", name.clone()).await.unwrap()["revert_after_s"], 15);
    assert_eq!(pc.screens(), desk(), "the portrait screen and the offset main one are back");
    time_runs_out().await;
    assert!(pc.becomes(flat()).await, "nobody kept it");
    assert_eq!(pc.w.lock().unwrap().applied, [1, 1], "both temporary: GNOME's own saved layout is untouched");

    pc.dropped("apply_profile", name.clone(), "apply").await;
    assert_eq!(pc.screens(), desk());
    time_runs_out().await;
    assert!(pc.becomes(flat()).await, "the deck dropped out during the switch");

    pc.call("apply_profile", name).await.unwrap();
    pc.call("keep", json!({})).await.unwrap();
    time_runs_out().await;
    assert_eq!(pc.screens(), desk(), "kept");
    assert_eq!(pc.call("profiles", json!({})).await.unwrap()["profiles"][0]["current"], true);
}

#[tokio::test]
async fn a_trial_cant_be_saved_but_a_layout_can_be_deleted_meanwhile() {
    let Some(pc) = pc().await else { return };
    saved_then_flat(&pc).await;
    pc.call("apply_profile", json!({ "name": "Desk" })).await.unwrap();
    assert!(pc.refused("save_profile", json!({ "name": "Trial" })).await.contains("Keep or undo"));
    assert_eq!(pc.call("delete_profile", json!({ "name": "Desk" })).await.unwrap()["profiles"], json!([]));
    time_runs_out().await;
    assert!(pc.becomes(flat()).await, "it still goes back, and not to the deleted one");
}

#[tokio::test]
async fn saves_and_deletes_at_once_all_count() {
    let Some(pc) = pc().await else { return };
    saved_then_flat(&pc).await;
    let save = |n: &str| pc.call("save_profile", json!({ "name": n }));
    let (a, b, c) = tokio::join!(save("A"), save("B"), pc.call("delete_profile", json!({ "name": "Desk" })));
    assert!(a.is_ok() && b.is_ok() && c.is_ok());
    let r = pc.call("profiles", json!({})).await.unwrap();
    let mut names: Vec<&str> = r["profiles"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect();
    names.sort_unstable();
    assert_eq!(names, ["A", "B"]);
}

#[tokio::test]
async fn a_missing_monitor_is_named_and_nothing_changes() {
    let Some(pc) = pc().await else { return };
    saved_then_flat(&pc).await;
    let alone = vec![(0, 0, 0, true, "DP-1".to_string())];
    pc.w.lock().unwrap().plug(&BOTH[..1]);
    pc.set(alone.clone());
    let r = pc.call("profiles", json!({})).await.unwrap();
    assert_eq!(r["profiles"][0]["missing"], json!(["ACME Tall"]));
    assert!(pc.refused("apply_profile", json!({ "name": "Desk" })).await.contains("ACME Tall isn't connected"));
    // another monitor on that port isn't the one it was saved for
    pc.w.lock().unwrap().plug(&[BOTH[0], ("HDMI-1", "Telly", "9")]);
    assert!(pc.refused("apply_profile", json!({ "name": "Desk" })).await.contains("ACME Tall isn't connected"));
    assert_eq!(pc.screens(), alone);
    assert!(pc.w.lock().unwrap().applied.is_empty());
}

#[tokio::test]
async fn a_monitor_on_another_port_is_found_again() {
    let Some(pc) = pc().await else { return };
    saved_then_flat(&pc).await;
    // the tall one took the wide one's port, which moved to a new one
    pc.w.lock().unwrap().plug(&[("DP-1", "Tall", "2"), ("DP-2", "Wide", "1")]);
    pc.set(vec![(0, 0, 0, true, "DP-1".into()), (1920, 0, 0, false, "DP-2".into())]);
    pc.call("apply_profile", json!({ "name": "Desk" })).await.unwrap();
    assert_eq!(pc.screens(), [(1920, 0, 1, false, "DP-1".into()), (0, 394, 0, true, "DP-2".into())]);
}

#[tokio::test]
async fn two_monitors_that_look_the_same_keep_their_places() {
    let Some(pc) = pc().await else { return };
    pc.w.lock().unwrap().plug(&[("DP-1", "Twin", ""), ("HDMI-1", "Twin", "")]);
    saved_then_flat(&pc).await;
    pc.call("apply_profile", json!({ "name": "Desk" })).await.unwrap();
    assert_eq!(pc.screens(), desk());
}

#[tokio::test]
async fn extra_display_never_gets_into_a_trial_or_a_saved_layout() {
    let Some(pc) = pc().await else { return };
    pc.w.lock().unwrap().plug(&[BOTH[0], BOTH[1], ("Meta-0", "Virtual", "0")]);
    let with_extra: Vec<Screen> = vec![
        (1920, 394, 0, true, "DP-1".into()),
        (3840, 0, 1, false, "HDMI-1".into()),
        (0, 394, 0, false, "Meta-0".into()),
    ];
    pc.set(with_extra.clone());
    let r = pc.call("save_profile", json!({ "name": "Desk" })).await.unwrap();
    assert_eq!(r["profiles"][0]["current"], true);
    assert!(pc.refused("apply_profile", json!({ "name": "Desk" })).await.contains("Close Extra Display"));
    assert_eq!(pc.screens(), with_extra);
    // gone again: the layout saved meanwhile is the plain desk
    pc.w.lock().unwrap().plug(BOTH);
    pc.set(flat());
    pc.call("apply_profile", json!({ "name": "Desk" })).await.unwrap();
    assert_eq!(pc.screens(), desk());
}

#[tokio::test]
async fn saving_replaces_by_name_and_has_a_limit() {
    let Some(pc) = pc().await else { return };
    saved_then_flat(&pc).await;
    let r = pc.call("save_profile", json!({ "name": "DESK" })).await.unwrap();
    assert_eq!(r["profiles"], json!([{ "name": "DESK", "current": true, "missing": [] }]), "replaced, not added");
    assert!(pc.refused("save_profile", json!({ "name": "   " })).await.contains("Give it a name"));
    for i in 1..profiles::MAX_PROFILES {
        pc.call("save_profile", json!({ "name": format!("Nº {i}") })).await.unwrap();
    }
    assert!(pc.refused("save_profile", json!({ "name": "one more" })).await.contains("Delete one first"));
    let r = pc.call("delete_profile", json!({ "name": "nº 1" })).await.unwrap();
    assert_eq!(r["profiles"].as_array().unwrap().len(), profiles::MAX_PROFILES - 1);
    assert!(pc.refused("delete_profile", json!({ "name": "nº 1" })).await.contains("no saved layout"));
    assert!(pc.refused("apply_profile", json!({ "name": "nº 1" })).await.contains("no saved layout"));
}

#[tokio::test]
async fn a_damaged_file_is_never_written_over() {
    let Some(pc) = pc().await else { return };
    saved_then_flat(&pc).await;
    let path = pc.m.profiles_path.clone().unwrap();
    std::fs::write(&path, "[{\"name\": \"Desk\", ").unwrap();
    for (method, p) in [("profiles", json!({})), ("save_profile", json!({ "name": "New" }))] {
        assert!(pc.refused(method, p).await.contains("damaged"));
    }
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "[{\"name\": \"Desk\", ");
}
