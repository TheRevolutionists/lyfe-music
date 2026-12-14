//! Switching a channel's effects on from its settings: each goes to its usual place in the chain
//! (tone, dynamics, distortion, chorus, delay, reverb, loudness), whatever is already there.

use soundcraft_dsp::Category;
use soundcraft_model::{AutoParam, Insert, Session, Track, TrackId};

/// The effects offered in the channel settings, in the order sound goes through them.
pub const CHAIN: [&str; 7] = ["lyfe_eq", "lyfe_punch", "lyfe_drive", "lyfe_chorus", "lyfe_delay", "lyfe_reverb", "lyfe_loud"];

/// Where in the chain an effect usually sits.
fn rank(plugin: &str) -> usize {
    if let Some(i) = CHAIN.iter().position(|p| *p == plugin) {
        return i;
    }
    if plugin == "maximizer" {
        return CHAIN.len() - 1;
    }
    match soundcraft_dsp::plugin_info(plugin).map(|i| i.category) {
        Some(Category::Eq) => 0,
        Some(Category::Dynamics) => 1,
        Some(Category::Harmonic | Category::PitchShift) => 2,
        Some(Category::Modulation) => 3,
        Some(Category::Delay) => 4,
        Some(Category::Reverb) => 5,
        _ => CHAIN.len() - 1,
    }
}

/// The slot holding `plugin` on a track.
pub fn slot_of(t: &Track, plugin: &str) -> Option<usize> {
    t.mixer.inserts.iter().position(|s| s.as_ref().is_some_and(|i| i.plugin == plugin))
}

/// Empties one slot at the place an effect of `rank` belongs, moving its neighbours along (with
/// their automation) when there is no gap. `None` when every slot is taken.
fn make_room(t: &mut Track, want: usize) -> Option<usize> {
    let slots = &mut t.mixer.inserts;
    let after = slots.iter().position(|s| s.as_ref().is_some_and(|i| rank(&i.plugin) > want));
    // The new effect goes just before slot `at`.
    let at = after.unwrap_or_else(|| slots.iter().rposition(Option::is_some).map_or(0, |i| i + 1));
    if after.is_none() && at < slots.len() {
        return Some(at);
    }
    if at > 0 && slots[at - 1].is_none() {
        return Some(at - 1);
    }
    let (slot, moved, by) = if let Some(free) = (at..slots.len()).find(|&i| slots[i].is_none()) {
        slots[at..=free].rotate_right(1);
        (at, at..free, 1i32)
    } else {
        let free = (0..at).rev().find(|&i| slots[i].is_none())?;
        slots[free..at].rotate_left(1);
        (at - 1, free + 1..at, -1)
    };
    for lane in &mut t.automation {
        if let AutoParam::Plugin { slot, .. } = &mut lane.param
            && moved.contains(&usize::from(*slot))
        {
            *slot = (i32::from(*slot) + by) as u8;
        }
    }
    Some(slot)
}

/// Adds `plugin` with its usual settings to its place in the chain. Returns the slot, or `None`
/// when every slot is taken.
pub fn add(s: &mut Session, track: TrackId, plugin: &str) -> Option<usize> {
    let info = soundcraft_dsp::plugin_info(plugin)?;
    let t = s.track_mut(track)?;
    let slot = make_room(t, rank(plugin))?;
    let mut ins = Insert::new(info.id);
    ins.params.extend(info.params.iter().map(|p| (p.id.to_string(), p.default)));
    *t.mixer.inserts.get_mut(slot)? = Some(ins);
    Some(slot)
}

/// Switches `plugin` on: un-bypasses the one on the track, or adds it with `start` set.
pub fn switch_on(s: &mut Session, track: TrackId, plugin: &str, start: &[(&str, f32)]) -> Option<usize> {
    if let Some(slot) = slot_of(s.track(track)?, plugin) {
        let ins = s.track_mut(track)?.mixer.inserts.get_mut(slot)?.as_mut()?;
        ins.bypass = false;
        ins.active = true;
        return Some(slot);
    }
    let slot = add(s, track, plugin)?;
    for (id, v) in start {
        set(s, track, slot, id, *v);
    }
    Some(slot)
}

/// Sets one control of the effect in `slot`, kept within its range. Returns whether it has it.
pub fn set(s: &mut Session, track: TrackId, slot: usize, id: &str, value: f32) -> bool {
    let Some(ins) = s.track_mut(track).and_then(|t| t.mixer.inserts.get_mut(slot)).and_then(Option::as_mut) else { return false };
    let Some(pi) = soundcraft_dsp::plugin_info(&ins.plugin).and_then(|i| i.params.iter().find(|p| p.id == id)) else { return false };
    ins.params.insert(id.to_string(), pi.clamp(value));
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use soundcraft_model::{AutomationLane, ChannelFormat, TrackKind};

    fn session() -> (Session, TrackId) {
        let mut s = crate::Engine::default().session().clone();
        let t = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, Some("Piano"));
        (s, t)
    }

    fn chain(s: &Session, t: TrackId) -> Vec<String> {
        s.track(t).unwrap().mixer.inserts.iter().flatten().map(|i| i.plugin.clone()).collect()
    }

    #[test]
    fn effects_go_in_order_however_they_are_switched_on() {
        for order in [[6, 5, 4, 3, 2, 1, 0], [3, 0, 6, 1, 5, 2, 4], [0, 1, 2, 3, 4, 5, 6]] {
            let (mut s, t) = session();
            for i in order {
                assert!(switch_on(&mut s, t, CHAIN[i], &[]).is_some());
            }
            assert_eq!(chain(&s, t), CHAIN);
        }
    }

    #[test]
    fn they_fit_around_effects_already_in_the_last_slots_and_take_automation_along() {
        let (mut s, t) = session();
        let last = s.track(t).unwrap().mixer.inserts.len() - 1;
        let tr = s.track_mut(t).unwrap();
        tr.mixer.inserts[last] = Some(Insert::new("room_reverb"));
        tr.automation.push(AutomationLane::new(AutoParam::Plugin { slot: last as u8, param: "mix".into() }));
        // Goes after the reverb, at the end: the reverb makes room.
        assert_eq!(switch_on(&mut s, t, "lyfe_loud", &[("amount", 9.0)]), Some(last));
        assert_eq!(switch_on(&mut s, t, "lyfe_delay", &[]), Some(last - 2));
        assert_eq!(chain(&s, t), ["lyfe_delay", "room_reverb", "lyfe_loud"]);
        let tr = s.track(t).unwrap();
        assert_eq!(tr.mixer.inserts[last].as_ref().unwrap().params["amount"], 9.0);
        assert_eq!(tr.automation[0].param, AutoParam::Plugin { slot: last as u8 - 1, param: "mix".into() });
    }

    #[test]
    fn a_full_track_says_no_and_changes_nothing() {
        let (mut s, t) = session();
        for x in &mut s.track_mut(t).unwrap().mixer.inserts {
            *x = Some(Insert::new("gain"));
        }
        let before = chain(&s, t);
        assert_eq!(switch_on(&mut s, t, "lyfe_eq", &[]), None);
        assert_eq!(chain(&s, t), before);
    }

    #[test]
    fn switching_on_again_keeps_the_settings() {
        let (mut s, t) = session();
        let slot = switch_on(&mut s, t, "lyfe_reverb", &[]).unwrap();
        assert!(set(&mut s, t, slot, "amount", 900.0));
        assert!(!set(&mut s, t, slot, "nothing", 1.0));
        s.track_mut(t).unwrap().mixer.inserts[slot].as_mut().unwrap().bypass = true;
        assert_eq!(switch_on(&mut s, t, "lyfe_reverb", &[("amount", 5.0)]), Some(slot));
        let ins = s.track(t).unwrap().mixer.inserts[slot].clone().unwrap();
        assert!(!ins.bypass);
        assert_eq!(ins.params["amount"], 100.0, "kept, within its range");
    }
}
