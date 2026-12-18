# GhastMC Launcher

[![License: MIT](https://img.shields.io/badge/License-MIT-eab308.svg)](LICENSE)

Official open-source Windows launcher and updater for **GhastMC** (`ghastmc.com`), built with Rust and native Edge WebView2 (~2.3 MB single executable).

> **Code Signing:** Free code signing provided by [SignPath.io](https://signpath.io/), certificate by [SignPath Foundation](https://signpath.org/). See [SECURITY.md](SECURITY.md) for our code signing and privacy policies.

---

## Özellikler
- **Tek Tıkla İndir, Kur ve Güncelle:** `https://api.ghastmc.com/api/launcher/manifest` üzerinden güncel sürümü, değişiklik notlarını ve `SHA-256` özetini otomatik kontrol eder.
- **Taşınabilir & Kurulumlu Mod:** Tek başına çalıştırıldığında `%LOCALAPPDATA%\GhastClient\client` klasörüne kurulum yapar; `GhastClient.exe` + `resources\` ile aynı klasörde ise kurulu istemciyi otomatik algılar.
- **Canlı Sunucu Durumu:** `play.ghastmc.com` adresine doğrudan Minecraft SLP pingi atarak canlı çevrimiçi oyuncu sayısını ve gecikmeyi (`ms`) gösterir.
- **Güvenli İndirme:** Yalnızca `HTTPS` indirmeleri kabul edilir, ZIP path-traversal engellenir ve `GhastClient.exe` her kurulumda `SHA-256` ile doğrulanır.

## Yerel Derleme (Windows / Rust)
```powershell
cargo build --release --locked
```
Çıktı: `target\release\GhastLauncher.exe`

---

## GitHub + SignPath Foundation Ücretsiz İmzalama Kurulumu

1. **Public GitHub Deposu Oluştur:**
   - GitHub'da herkese açık (Public) bir depo aç (ör. `GhastMC/ghast-launcher`) ve bu klasördeki tüm dosyaları (`target/` hariç) `main` dalına yükle.
   - `v1.0.0` etiketiyle ilk sürümü yayınla (`git tag v1.0.0 && git push origin v1.0.0`) — `.github/workflows/release.yml` otomatik olarak `GhastLauncher.exe` derleyip **Releases** sayfasına yükler.
2. **SignPath Foundation Başvurusu Yap:**
   - https://signpath.org adresinden **Open Source Code Signing** başvuru formunu doldur (GitHub depo linkini, `LICENSE` ve `SECURITY.md` dosyalarını göster).
3. **Onay Sonrası Otomatik İmzalamayı Aktif Et:**
   - GitHub deposunda **Settings → Secrets and variables → Actions** altına şu 4 değeri ekle:
     - **Variable** `SIGNPATH_ENABLED` = `true`
     - **Variable** `SIGNPATH_ORG_ID` = *(SignPath Organization ID)*
     - **Variable** `SIGNPATH_PROJECT_SLUG` = *(SignPath Project Slug, ör. `ghast-launcher`)*
     - **Secret** `SIGNPATH_API_TOKEN` = *(SignPath CI User API Token)*
   - Bundan sonra her `v*` etiketi (ör. `v1.0.1`) gönderdiğinde GitHub Actions otomatik olarak **SignPath Foundation imzalı `GhastLauncher.exe`** üretip Releases'a yükler!
