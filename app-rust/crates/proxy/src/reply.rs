//! Yanıt yazıcılarının ortak yüzü; vekil katmanı hangi protokole yazdığını bilmeden akışı yürütür.

use crate::engine_stream::{Delta, Finish, Usage};

pub trait ReplyWriter: Send {
    /// Yanıtın ilk olayları; motor daha konuşmadan gönderilebilir.
    fn start(&mut self) -> String;
    fn delta(&mut self, delta: Delta) -> String;
    /// Son olaylar. Başarısız bitiş, başarılı gibi kapatılmaz.
    fn finish(&mut self, finish: &Finish, usage: Usage) -> String;
    /// Uzun sessizlikte bağlantıyı ayakta tutan olay.
    fn keep_alive(&mut self) -> String;
    fn healed(&self) -> u32;
    fn tool_calls(&self) -> u32;
}
