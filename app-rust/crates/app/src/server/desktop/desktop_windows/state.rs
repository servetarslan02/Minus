//! Sohbet başına son görülen ekran ve sıra kilidi.

use super::*;

/// Modele en son gösterilen alan ve (resim gösterildiyse) o andaki ekran.
pub(super) struct Seen {
    pub(super) area: Area,
    pub(super) frame: Option<Frame>,
    pub(super) at: Instant,
    /// Hedefi değişmiş bir tık bir kez durdurulur; sürekli oynayan bir ekranda iş kilitlenmez.
    pub(super) refused: bool,
}

/// Her sohbetin son gördüğü; biri yakın görüntü alınca ötekinin koordinatları kaymaz. Bir ekran ~8 MB tutar, en yeni birkaçı kalır.
pub(super) static SEEN: Mutex<Vec<(String, Seen)>> = Mutex::new(Vec::new());

pub(super) const CHATS_KEPT: usize = 4;

/// `TURN` elindeyken işi yapan sohbet ve model.
pub(super) static WHO: Mutex<Option<Caller>> = Mutex::new(None);

/// Fare ve klavye tektir; iki sohbet aynı anda kullanamaz.
pub(super) static TURN: Mutex<()> = Mutex::new(());

pub(super) fn who() -> Caller {
    WHO.locked().clone().unwrap_or_default()
}

pub(super) fn seen<T>(read: impl FnOnce(&mut Seen) -> T) -> Option<T> {
    let chat = who().chat;
    SEEN.locked().iter_mut().find(|(c, _)| *c == chat).map(|(_, s)| read(s))
}

pub(super) fn set_seen(new: Seen) {
    let chat = who().chat;
    let mut all = SEEN.locked();
    all.retain(|(c, _)| *c != chat);
    all.push((chat, new));
    let extra = all.len().saturating_sub(CHATS_KEPT);
    all.drain(..extra);
}
