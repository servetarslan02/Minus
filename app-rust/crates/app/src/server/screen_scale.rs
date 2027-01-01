//! Modelin ekran koordinatını hangi ölçekte yazdığı. Varsayılan 0-1000; son resmin pikselini yazan bir model için
//! `desktop_control` `set_coordinate_scale` ile değişir ve model başına `ekran-olcegi.json` içinde kalır.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Scale {
    #[default]
    Thousand,
    Pixel,
}

impl Scale {
    /// `(w, h)` boyundaki resmin sağ alt köşesi bu ölçekte nedir?
    pub(super) fn corner(self, (w, h): (u32, u32)) -> (f64, f64) {
        match self {
            Self::Thousand => (1000.0, 1000.0),
            Self::Pixel => (w.max(1) as f64, h.max(1) as f64),
        }
    }

    pub(super) fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "0-1000" | "1000" | "normalized" => Some(Self::Thousand),
            "pixel" | "pixels" | "piksel" | "px" => Some(Self::Pixel),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Thousand => "0-1000",
            Self::Pixel => "pixel",
        }
    }
}

/// Ekran aracını çağıran sohbet ve model; sohbetlerin son görüntüsü ve ölçeği birbirine karışmaz.
#[derive(Clone, Debug, Default)]
pub(super) struct Caller {
    pub chat: String,
    pub model: String,
    pub data_dir: PathBuf,
}

/// Modelin ölçek dışı koordinat yazdığı anlar (model başına, son geçerli kullanımdan beri kaç kullanım geçti).
static STRAYS: Mutex<Vec<(String, u32)>> = Mutex::new(Vec::new());
static WRITING: Mutex<()> = Mutex::new(());

impl Caller {
    fn file(&self) -> PathBuf {
        self.data_dir.join("ekran-olcegi.json")
    }

    fn saved(&self) -> Value {
        fs::read_to_string(self.file()).ok().and_then(|t| serde_json::from_str(&t).ok()).filter(Value::is_object).unwrap_or_else(|| json!({}))
    }

    pub(super) fn scale(&self) -> Scale {
        self.saved()[&self.model].as_str().and_then(Scale::parse).unwrap_or_default()
    }

    pub(super) fn set_scale(&self, scale: Scale) -> Result<String, String> {
        let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        let mut all = self.saved();
        all[&self.model] = json!(scale.name());
        fs::create_dir_all(&self.data_dir).and_then(|_| fs::write(self.file(), all.to_string())).map_err(|e| format!("ölçek kaydedilemedi: {e}"))?;
        Ok(format!("Koordinat ölçeği bu model için artık {}.", if scale == Scale::Pixel { "son resmin pikseli" } else { "0-1000" }))
    }

    /// Ölçeğe uyan bir koordinat kullanıldı.
    pub(super) fn in_scale(&self) {
        let mut all = STRAYS.lock().unwrap_or_else(|e| e.into_inner());
        all.iter_mut().filter(|s| s.0 == self.model).for_each(|s| s.1 += 1);
        all.retain(|s| s.1 < 10);
    }

    /// 0-1000 dışında ama son resmin pikselleri içinde bir koordinat geldi. Tek sefer yanlışlık olabilir; on kullanım
    /// içinde ikinci kez olursa model piksel yazıyordur ve ölçek kendiliğinden değişir.
    pub(super) fn is_really_pixel(&self) -> bool {
        let mut all = STRAYS.lock().unwrap_or_else(|e| e.into_inner());
        if all.iter().any(|s| s.0 == self.model) {
            all.retain(|s| s.0 != self.model);
            drop(all);
            return self.set_scale(Scale::Pixel).is_ok();
        }
        all.push((self.model.clone(), 0));
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scale_is_kept_per_model_and_changes_only_on_repeated_evidence() {
        let dir = std::env::temp_dir().join(format!("minus_olcek_{}", std::process::id()));
        let who = |model: &str| Caller { chat: "s".into(), model: model.into(), data_dir: dir.clone() };
        assert_eq!(who("a").scale(), Scale::Thousand);
        who("a").set_scale(Scale::Pixel).unwrap();
        assert_eq!((who("a").scale(), who("b").scale()), (Scale::Pixel, Scale::Thousand));
        who("a").set_scale(Scale::Thousand).unwrap();
        assert_eq!(who("a").scale(), Scale::Thousand);
        assert!(!who("b").is_really_pixel(), "ilk sapma yalnızca uyarıdır");
        (0..10).for_each(|_| who("b").in_scale());
        assert!(!who("b").is_really_pixel(), "araya on doğru kullanım girdi");
        who("b").in_scale();
        assert!(who("b").is_really_pixel());
        assert_eq!((who("b").scale(), who("a").scale()), (Scale::Pixel, Scale::Thousand));
        fs::write(dir.join("ekran-olcegi.json"), "bozuk").unwrap();
        assert_eq!(who("b").scale(), Scale::Thousand);
        assert_eq!(Scale::parse("Piksel"), Some(Scale::Pixel));
        assert_eq!(Scale::parse("yüzde"), None);
        let _ = fs::remove_dir_all(&dir);
    }
}
