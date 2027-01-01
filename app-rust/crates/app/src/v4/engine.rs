//! Motora giden isteklerin ortak sırası: sohbet öne geçer, arka plan işleri bekler.

use minus_engine::AdmissionController;
use std::sync::{Arc, OnceLock};

pub fn global_admission() -> &'static Arc<AdmissionController> {
    static CTRL: OnceLock<Arc<AdmissionController>> = OnceLock::new();
    CTRL.get_or_init(|| AdmissionController::new(4))
}
