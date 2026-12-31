//! Minus'un adla yönettiği uzun ömürlü alt süreçler (motorlar, ses sunucuları, tünel).

use crate::process::{assign_child_to_global_job, terminate_tree, wait_exit};
use crate::self_kill_guard;
use std::{
    collections::BTreeMap,
    process::{Child, ExitStatus},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

const STOP_WAIT: Duration = Duration::from_secs(2);
/// Çıkan sürecin durum ekranında görünmeye devam edeceği süre.
const EXITED_ENTRY_TTL: Duration = Duration::from_secs(60);

#[derive(Clone, Debug)]
pub struct ManagedProcessInfo {
    pub name: String,
    pub pid: u32,
    pub kill_on_close: bool,
    pub in_job: bool,
    pub started_at_ms: i64,
    pub restarts: u32,
    pub alive: bool,
    /// Açılışını tamamladığı görüldü mü?
    pub ready: bool,
}

struct Tracked {
    child: Child,
    kill_on_close: bool,
    in_job: bool,
    started_at_ms: i64,
    restarts: u32,
    exited_at: Option<Instant>,
    ready: bool,
}

impl Tracked {
    /// Canlı mı? Çıktığı ilk anda PID korumadan çıkar; aynı PID'yi alan başka süreç etkilenmesin.
    fn poll_alive(&mut self) -> bool {
        if self.exited_at.is_none() && !matches!(self.child.try_wait(), Ok(None)) {
            self.exited_at = Some(Instant::now());
            self_kill_guard().unprotect_pid(self.child.id());
        }
        self.exited_at.is_none()
    }

    fn begin_stop(&mut self) {
        self_kill_guard().unprotect_pid(self.child.id());
        terminate_tree(&mut self.child);
    }

    fn finish_stop(mut self, name: &str, deadline: Instant) {
        if !wait_exit(&mut self.child, deadline.saturating_duration_since(Instant::now())) {
            eprintln!("[supervisor] {name} (PID {}) kapanma süresini aştı", self.child.id());
        }
    }
}

#[derive(Default)]
pub struct ProcessSupervisor {
    children: Mutex<BTreeMap<String, Tracked>>,
}

impl ProcessSupervisor {
    pub fn new() -> Arc<Self> {
        Arc::default()
    }

    fn children(&self) -> MutexGuard<'_, BTreeMap<String, Tracked>> {
        self.children.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Süreci adıyla kaydeder; aynı adlı eskisi varsa kapatılır. `kill_on_close` süreci Minus'un
    /// ömrüne bağlar: Minus çökse bile işletim sistemi onu kapatır.
    pub fn register_child(&self, name: &str, child: Child, kill_on_close: bool) -> u32 {
        let pid = child.id();
        let in_job = kill_on_close && assign_child_to_global_job(&child);
        self_kill_guard().protect_pid(pid);
        let old = {
            let mut children = self.children();
            let restarts = children.get(name).map_or(0, |old| old.restarts + 1);
            children.insert(
                name.to_string(),
                Tracked {
                    child,
                    kill_on_close,
                    in_job,
                    started_at_ms: crate::now_ms(),
                    restarts,
                    exited_at: None,
                    ready: false,
                },
            )
        };
        if let Some(mut old) = old {
            if old.poll_alive() {
                old.begin_stop();
            }
            old.finish_stop(name, Instant::now() + STOP_WAIT);
        }
        pid
    }

    /// Süreç kendiliğinden kapandıysa çıkış durumu.
    pub fn exit_status(&self, name: &str) -> Option<ExitStatus> {
        self.children().get_mut(name)?.child.try_wait().ok().flatten()
    }

    pub fn is_registered(&self, name: &str) -> bool {
        self.children().contains_key(name)
    }

    pub fn mark_ready(&self, name: &str) {
        if let Some(tracked) = self.children().get_mut(name) {
            tracked.ready = true;
        }
    }

    /// Çalışır haldeyken çöktü mü? Hiç açılamamış, durdurulmuş ya da sıfır koduyla kapanmış süreç çökmüş sayılmaz.
    pub fn is_lost(&self, name: &str) -> bool {
        self.children().get_mut(name).is_some_and(|t| {
            t.ready && !t.poll_alive() && !matches!(t.child.try_wait(), Ok(Some(status)) if status.success())
        })
    }

    /// Süreci alt süreçleriyle kapatır. Kayıtlı değilse `false`.
    pub fn stop_child(&self, name: &str) -> bool {
        let Some(mut tracked) = self.children().remove(name) else {
            return false;
        };
        if tracked.poll_alive() {
            tracked.begin_stop();
        }
        tracked.finish_stop(name, Instant::now() + STOP_WAIT);
        true
    }

    /// Minus kapanırken bağlı süreçlerin hepsini birlikte kapatır; `kill_on_close = false` olanlar
    /// (sıcak tutulan motor) çalışmayı sürdürür.
    pub fn shutdown_all(&self) {
        let mut stopping: Vec<_> = self.children().extract_if(.., |_, t| t.kill_on_close).collect();
        for (_, tracked) in &mut stopping {
            if tracked.poll_alive() {
                tracked.begin_stop();
            }
        }
        let deadline = Instant::now() + STOP_WAIT;
        for (name, tracked) in stopping {
            tracked.finish_stop(&name, deadline);
        }
    }

    /// Yönetilen süreçlerin durumu. Çıkanlar bir dakika daha listelenir; kayıtları durdurulana dek silinmez.
    pub fn snapshot(&self) -> Vec<ManagedProcessInfo> {
        let mut children = self.children();
        children
            .iter_mut()
            .filter_map(|(name, t)| {
                let listed = t.poll_alive() || t.exited_at.is_some_and(|at| at.elapsed() < EXITED_ENTRY_TTL);
                listed.then_some((name, t))
            })
            .map(|(name, t)| ManagedProcessInfo {
                name: name.clone(),
                pid: t.child.id(),
                kill_on_close: t.kill_on_close,
                in_job: t.in_job,
                started_at_ms: t.started_at_ms,
                restarts: t.restarts,
                alive: t.exited_at.is_none(),
                ready: t.ready,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    fn cmd(line: &str) -> Child {
        Command::new("cmd")
            .args(["/C", line])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    }

    fn long_running() -> Child {
        cmd("ping -n 60 127.0.0.1 >NUL")
    }

    fn may_kill(pid: u32) -> bool {
        self_kill_guard().check_shell_command(&format!("taskkill /F /PID {pid}")).is_ok()
    }

    #[test]
    fn replacing_and_stopping_moves_protection_with_the_process() {
        let sup = ProcessSupervisor::new();
        let first = sup.register_child("engine", long_running(), true);
        assert!(!may_kill(first));
        let second = sup.register_child("engine", long_running(), true);
        assert!(may_kill(first) && !may_kill(second));
        let snap = sup.snapshot();
        assert_eq!(snap.len(), 1);
        assert_eq!((snap[0].pid, snap[0].restarts), (second, 1));
        assert!(snap[0].alive && snap[0].in_job);
        assert!(sup.stop_child("engine"));
        assert!(!sup.stop_child("engine"));
        assert!(may_kill(second) && sup.snapshot().is_empty());
    }

    #[test]
    fn exited_child_is_reported_and_unprotected() {
        let sup = ProcessSupervisor::new();
        let pid = sup.register_child("short", cmd("exit 0"), true);
        let exited = (0..200).any(|_| {
            std::thread::sleep(Duration::from_millis(20));
            sup.snapshot().iter().any(|p| !p.alive)
        });
        assert!(sup.exit_status("short").is_some_and(|s| s.success()));
        assert!(exited && may_kill(pid));
    }

    #[test]
    fn only_a_working_process_that_crashed_is_lost() {
        let sup = ProcessSupervisor::new();
        let lost_after = |line: &str, ready: bool| {
            sup.register_child("engine", cmd(line), true);
            if ready {
                sup.mark_ready("engine");
            }
            assert!((0..200).any(|_| {
                std::thread::sleep(Duration::from_millis(20));
                sup.exit_status("engine").is_some()
            }));
            sup.is_lost("engine")
        };
        assert!(!sup.is_lost("engine"));
        assert!(!lost_after("exit 3", false), "hiç açılamadı");
        assert!(!lost_after("exit 0", true), "kendisi kapandı");
        assert!(lost_after("exit 3", true));

        // Durum ekranından düşen çökmüş süreç yine bilinir.
        sup.children().get_mut("engine").unwrap().exited_at = Instant::now().checked_sub(EXITED_ENTRY_TTL * 2);
        assert!(sup.snapshot().is_empty());
        assert!(sup.is_lost("engine") && sup.is_registered("engine"));

        sup.register_child("engine", long_running(), true);
        sup.mark_ready("engine");
        assert!(!sup.is_lost("engine"));
        assert!(sup.stop_child("engine"));
        assert!(!sup.is_lost("engine") && !sup.is_registered("engine"), "durdurulan motor çökmüş sayılmaz");
    }

    #[test]
    fn shutdown_closes_everything_but_the_warm_engine() {
        let sup = ProcessSupervisor::new();
        let warm = sup.register_child("llama-server", long_running(), false);
        for name in ["a", "b", "c"] {
            sup.register_child(name, long_running(), true);
        }
        let started = Instant::now();
        sup.shutdown_all();
        assert!(started.elapsed() < STOP_WAIT);
        let snap = sup.snapshot();
        assert_eq!(snap.len(), 1);
        assert_eq!(snap[0].pid, warm);
        assert!(sup.stop_child("llama-server"));
    }
}
