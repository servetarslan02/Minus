//! Alt süreçlerin ömrü: Windows Job Object bağları ve süreç ağacını kapatma.

use std::{
    collections::HashMap,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    process::Child,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};
use windows::{
    core::Result as WinResult,
    Win32::{
        Foundation::{FILETIME, HANDLE},
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
                TH32CS_SNAPPROCESS,
            },
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
                SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
                JOB_OBJECT_LIMIT, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK,
            },
            Threading::{
                GetProcessTimes, OpenProcess, TerminateProcess, PROCESS_QUERY_LIMITED_INFORMATION,
                PROCESS_TERMINATE,
            },
        },
    },
};

const EXIT_WAIT: Duration = Duration::from_millis(1500);

/// Bir süreç grubunu birlikte yöneten Windows Job Object.
pub struct Job(OwnedHandle);

impl Job {
    /// Kendi başına sınır koymayan iş; yalnızca `terminate` ile toplu kapatmak içindir.
    pub fn new() -> WinResult<Self> {
        Self::with_limits(JOB_OBJECT_LIMIT(0))
    }

    fn with_limits(flags: JOB_OBJECT_LIMIT) -> WinResult<Self> {
        // SAFETY: tanıtıcı yeni oluşturuldu ve sahipliği yalnızca `OwnedHandle`'a geçer;
        // sınır yapısı çağrı boyunca yaşar ve boyutu doğru verilir.
        unsafe {
            let raw = CreateJobObjectW(None, None)?;
            let job = Self(OwnedHandle::from_raw_handle(raw.0));
            if flags.0 != 0 {
                let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                info.BasicLimitInformation.LimitFlags = flags;
                SetInformationJobObject(
                    raw,
                    JobObjectExtendedLimitInformation,
                    (&raw const info).cast(),
                    size_of_val(&info) as u32,
                )?;
            }
            Ok(job)
        }
    }

    pub fn assign(&self, child: &Child) -> WinResult<()> {
        // SAFETY: iki tanıtıcı da ödünç alınan nesnelerce açık tutulur.
        unsafe { AssignProcessToJobObject(HANDLE(self.0.as_raw_handle()), HANDLE(child.as_raw_handle())) }
    }

    pub fn terminate(&self) {
        // SAFETY: tanıtıcı `self` yaşadıkça açıktır. İş zaten boşsa yapılacak bir şey yoktur.
        let _ = unsafe { TerminateJobObject(HANDLE(self.0.as_raw_handle()), 1) };
    }
}

/// Minus kapandığında (çökse bile) işletim sisteminin kapatacağı süreçlerin işi.
static APP_JOB: Mutex<Option<Job>> = Mutex::new(None);
/// Yalnızca kabuğun kendisini bağlayan iş; kabuğun açtıkları serbest kalır.
static SHELL_JOB: Mutex<Option<Job>> = Mutex::new(None);

fn assign_to(slot: &Mutex<Option<Job>>, flags: JOB_OBJECT_LIMIT, child: &Child) -> bool {
    let mut slot = slot.lock().unwrap_or_else(PoisonError::into_inner);
    let result = (|| {
        if slot.is_none() {
            *slot = Some(Job::with_limits(flags)?);
        }
        slot.as_ref().map_or(Ok(()), |job| job.assign(child))
    })();
    if let Err(e) = &result {
        eprintln!("[process] PID {} uygulamaya bağlanamadı: {e}", child.id());
    }
    result.is_ok()
}

/// Süreci ve doğuracağı bütün süreçleri Minus'un ömrüne bağlar (motorlar, MCP sunucuları, arka plan işleri).
pub fn assign_child_to_global_job(child: &Child) -> bool {
    assign_to(&APP_JOB, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, child)
}

/// Komut kabuğunu Minus'un ömrüne bağlar; kabuktan açılan uygulamalar (ör. kullanıcı için açılan
/// Not Defteri) Minus kapanınca açık kalır.
pub fn assign_shell_to_job(child: &Child) -> bool {
    assign_to(
        &SHELL_JOB,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK,
        child,
    )
}

/// Süreci bütün alt süreçleriyle kapatır ve çıkmasını kısa süre bekler.
pub fn kill_process_tree(child: &mut Child) {
    terminate_tree(child);
    wait_exit(child, EXIT_WAIT);
}

/// Sürecin çıkmasını en çok `timeout` kadar bekler; çıktıysa `true`.
pub(crate) fn wait_exit(child: &mut Child, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            Ok(None) | Err(_) => return false,
        }
    }
}

/// Ağaçtaki her sürece kapanma emri verir, beklemez. Job Object tek başına yetmez: Mağaza sürümü
/// PowerShell'in başlattığı süreçler ata işin dışında kalır.
///
/// Açık tutulan tanıtıcılar PID'lerin yeniden kullanılmasını önler; doğum zamanı karşılaştırması
/// da eski bir PID'yi taşıyan ilgisiz süreçleri ayıklar.
pub(crate) fn terminate_tree(child: &mut Child) {
    let Some(root_born) = born_at(HANDLE(child.as_raw_handle())) else {
        let _ = child.kill();
        return;
    };
    let _ = child.kill();
    let mut tree: HashMap<u32, (u64, Option<OwnedHandle>)> = HashMap::new();
    tree.insert(child.id(), (root_born, None));
    // Kapatma sürerken doğan süreçler sonraki turda yakalanır.
    for _ in 0..32 {
        let mut grew = false;
        for (pid, parent) in running_processes() {
            if tree.contains_key(&pid) {
                continue;
            }
            let Some(&(parent_born, _)) = tree.get(&parent) else { continue };
            // SAFETY: açılan tanıtıcının sahipliği hemen `OwnedHandle`'a geçer.
            let opened = unsafe {
                OpenProcess(PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
                    .map(|h| OwnedHandle::from_raw_handle(h.0))
            };
            let Ok(handle) = opened else { continue };
            let raw = HANDLE(handle.as_raw_handle());
            let Some(born) = born_at(raw).filter(|&born| born >= parent_born) else { continue };
            // SAFETY: tanıtıcı açık ve sonlandırma hakkı var. Süreç bu arada çıktıysa hata önemsizdir.
            let _ = unsafe { TerminateProcess(raw, 1) };
            tree.insert(pid, (born, Some(handle)));
            grew = true;
        }
        if !grew {
            break;
        }
    }
}

fn born_at(process: HANDLE) -> Option<u64> {
    let [mut born, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: çağıran geçerli bir süreç tanıtıcısı verir; çıktı yapıları yereldir.
    unsafe { GetProcessTimes(process, &mut born, &mut exited, &mut kernel, &mut user) }.ok()?;
    Some(u64::from(born.dwHighDateTime) << 32 | u64::from(born.dwLowDateTime))
}

/// Çalışan süreçlerin `(pid, üst pid)` listesi.
fn running_processes() -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    // SAFETY: anlık görüntü tanıtıcısı `OwnedHandle` ile kapanır; `dwSize` belgelendiği gibi ayarlanır.
    unsafe {
        let Ok(raw) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let _snapshot = OwnedHandle::from_raw_handle(raw.0);
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(raw, &mut entry);
        while more.is_ok() {
            out.push((entry.th32ProcessID, entry.th32ParentProcessID));
            more = Process32NextW(raw, &mut entry);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::process::{Command, Stdio};

    fn cmd(line: &str) -> Child {
        cmd_with_stdout(line, Stdio::null())
    }

    fn cmd_with_stdout(line: &str, stdout: Stdio) -> Child {
        Command::new("cmd")
            .args(["/C", line])
            .stdin(Stdio::null())
            .stdout(stdout)
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    }

    /// `pid`'in çocuğu doğana kadar bekler.
    fn child_of(pid: u32) -> u32 {
        for _ in 0..200 {
            if let Some((child, _)) = running_processes().into_iter().find(|&(_, parent)| parent == pid) {
                return child;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("alt süreç doğmadı");
    }

    fn is_running(pid: u32) -> bool {
        running_processes().iter().any(|&(p, _)| p == pid)
    }

    fn gone(pid: u32) -> bool {
        (0..150).any(|_| {
            std::thread::sleep(Duration::from_millis(20));
            !is_running(pid)
        })
    }

    #[test]
    fn tree_kill_reaches_grandchildren() {
        let mut root = cmd("cmd /C ping -n 60 127.0.0.1");
        let middle = child_of(root.id());
        let leaf = child_of(middle);
        kill_process_tree(&mut root);
        assert!(gone(middle) && gone(leaf));
    }

    #[test]
    fn job_terminate_stops_members() {
        let job = Job::new().unwrap();
        let mut child = cmd("ping -n 60 127.0.0.1 >NUL");
        job.assign(&child).unwrap();
        job.terminate();
        assert!(wait_exit(&mut child, Duration::from_secs(3)));
    }

    #[test]
    fn closing_app_job_kills_descendants_but_shell_job_spares_them() {
        for (flags, survives) in [
            (JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, false),
            (JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK, true),
        ] {
            let job = Job::with_limits(flags).unwrap();
            // Torun, atama yapıldıktan sonra doğsun diye kısa bir bekleme.
            let mut shell = cmd_with_stdout("ping -n 2 127.0.0.1 >NUL & ping -n 60 127.0.0.1", Stdio::piped());
            job.assign(&shell).unwrap();
            // Süreç listesinde görünen torun henüz kurulmamış olabilir; ilk çıktısı çalıştığını gösterir.
            let mut stdout = shell.stdout.take().unwrap();
            stdout.read_exact(&mut [0]).unwrap();
            let grandchild = child_of(shell.id());
            drop(job);
            assert!(wait_exit(&mut shell, Duration::from_secs(3)), "kabuk her durumda kapanır");
            assert_eq!(gone(grandchild), !survives);
            kill_process_tree(&mut shell);
            assert!(gone(grandchild));
        }
    }
}
