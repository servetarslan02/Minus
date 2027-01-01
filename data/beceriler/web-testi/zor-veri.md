# Arayüzü zorlayan gerçekçi veriler

Anlamsız uzun metin ("aaaa...") kullanma; gerçek bir kullanıcının girebileceği değerlerle dene. Farklı zorlukları farklı satırlara dağıt. Veriyi uygulamanın formundan ya da örnek veri dosyasından ver; HTML'i elle değiştirme. Varsa veritabanı ya da şemadaki sınırı da dene.

| Alan | Değerler |
|---|---|
| Ad | `Jo`, `Abdurrahman Cahit Büyükkaraman-Zeytinoğlu`, `İpek Işık`, `O'Neil`, `Mehmet` (soyadsız) |
| E-posta | `bartholomew.fitzgerald@northwind-industries-holdings.example.com`, `a@b.co`, `ali@`, baştaki ve sondaki boşluk |
| Tutar | `0`, `-15`, `0,1`, `1.234.567,89`, `999999999999`, boş |
| Adet | 0, 1, 2, 1.284 |
| Tarih | bugün, 29 Şubat, 31 Aralık 23:59, çok eski, gelecek |
| Serbest metin | boş, yalnızca boşluk, 2 satır, 2.000 karakter, `<b>kalın</b>`, `&amp;`, `👨‍👩‍👧`, `مرحبا` |
| Dosya adı | `Teklif (son) v12 – düzeltilmiş ŞUBAT.pdf` |
| Resim | yok, bozuk adres, çok geniş, çok uzun |
| Liste | boş, 1, 3, 1.000 kayıt, aramada sonuç yok |

Büyük/küçük harf: `İSTANBUL` ile `istanbul`, `ışık` ile `IŞIK` aramada birbirini bulmalı.

## Görünen belirti ve olağan çözümü
| Görünen | Çözüm |
|---|---|
| Metin kutudan taşıyor, sağdaki düğme ekran dışında | Metin sütununa `min-width: 0`, düğmeye `flex-shrink: 0` |
| E-posta ya da adres kenardan çıkıyor | `overflow-wrap: anywhere` |
| Avatar ezilip oval olmuş | `flex-shrink: 0` |
| Etiket iki satıra bölünmüş | `white-space: nowrap; flex-shrink: 0` |
| `undefined`, `NaN`, `null` görünüyor | Boş değeri karşıla |
| `1234567.5` | `Intl.NumberFormat("tr-TR")` |
| Uzun ad `...` ile kesilmiş, tamamı görülemiyor | `title` ya da ayrıntı ekranı; tutar ve tarihi hiç kesme |
| Dosya adlarının sonu kesilince hepsi aynı | Ortadan kısalt |
| Boş liste beyaz ekran | Açıklama ve ilk adım düğmesi |
| `<b>` ya da `&amp;` yazı olarak görünüyor | Kaçış iki kez yapılmış; bir kez, gösterirken yap |
| Kalın yazı gerçekten kalın çıkıyor | Güvenlik açığı: kullanıcı metni HTML olarak basılıyor. Önce bunu bildir |
| 1.000 satırda takılma | Sayfala ya da yalnızca görünen satırları çiz |
| İki tıklamada iki kayıt | İstek sürerken düğmeyi kapat |
