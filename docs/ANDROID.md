# Android

**Bu paket bugünkü GenMC Launcher (Android 1.0.1) ile çalışmaz.** Dokunmatik sürüm hazır ve masaüstüyle aynı kaynaktan
derlenir, fakat Android oyununun motoru henüz tekrar özelliğini içermiyor. Masaüstü sürümünü telefona kurmak da işe yaramaz.

## Neden

Android oyunu 26.3 tabanlıdır ve 1 Kasım 2026 motorundan gelir. Bu motorda modun dayandığı şeyler yoktur:

| Gereken | Android'de bugün |
| --- | --- |
| Paket kaydı (`recording_start`) ve `recordings/*.mcpr` | Yok |
| Tekrar oynatma ve sarma (`replay_open`, `replay_seek`) | Yok |
| Kamera, görüş açısı ve sis kancaları | Yok |
| Görüntü alma (`request_screenshot`, `screenshot` kancası) | Yok |
| Yeni mod taşıması (`cargo horizon-mod build --wasm`, 26.4.1) | Eski arayüz: `horizon-mod-sdk` bileşenleri |

Bunlar moddan eklenemez, motorun parçasıdır.

## Yapılması gereken

1. Android dalını masaüstünün motor sürümüne taşı: `0ee5716f88bfaa425dfff7755b64244b5e99f17d` (26.4.1).
2. `horizon-mod-wasm` çalıştırıcısını Android hedeflerinde aç. Bugün 32 bit kütüphaneler (`armeabi-v7a`, `x86`) mod
   çalıştırıcısı olmadan derleniyor; onlarda ayrıca Wasmtime desteği gerekir.
3. Dokunmayı mod ekranlarına fare olayı olarak ilet (basma, sürükleme, bırakma).
4. Uygulamanın mod sayfasına `https://raw.githubusercontent.com/GenMC-tr/genmc-mods/main/index.json` listesini ekle. İndirilen
   paketi boyut ve SHA-256 ile denetleyip oyun klasöründeki `horizon-mods/` altına yaz.

O zaman kurulum: `genmc_replay-android-preview.hmod` dosyasını `horizon-mods/genmc_replay.hmod` olarak kopyala ve Modlar sayfasında aç.

## Pakette ne var

- Mod WebAssembly'dir: `.so` dosyası ve ABI klasörü yoktur, tek paket bütün mimariler içindir.
- Ekranda uçuş düğmeleri, sürükleyerek bakma, dokunarak bir varlığı izleme, basılı tutarak anahtar kare düzenleme.
- Varsayılan video 1280x720, 30 FPS, 8 Mbps; düşük bellekle video açık; bellek sınırı 1 GiB.
- Aynı seçenekler masaüstünde de ayarlardadır: **Dokunmatik kontroller** ve **Düşük bellekle video**.

---

**This package does not run in today's GenMC Launcher for Android (1.0.1).** The touch build is ready and comes from the
desktop version's source, but the Android game's engine (26.3, from 1 November 2026) has no recording, playback, camera or
picture calls and uses an older mod interface. A mod can't add those. The Android game first has to move to engine build
`0ee5716` with its mod runtime turned on, pass touches to mod screens and list GenMC's mod index. The package is WebAssembly,
so one file serves every ABI. It has not been tried on a device.
