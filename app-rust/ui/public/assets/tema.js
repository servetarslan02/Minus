// Seçili tema ilk boyamadan önce uygulanır. Ayrı dosyadır: sunucunun güvenlik kuralı sayfaya gömülü betiği çalıştırmaz.
try { if (localStorage.getItem("minus-theme") === "light") document.documentElement.dataset.theme = "light"; } catch {}
