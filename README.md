# GenMC Replay (Tekrar Modu)

[English below](#english)

GenMC PC Launcher'daki oyun (Java 26.4.1) için kayıt, tekrar izleme, kamera yolu ve video oluşturma modu.
[ReplayMod](https://www.replaymod.com/) 2.6.28'in Rust'a taşınmış, resmî olmayan bir uyarlamasıdır. FFmpeg ya da başka
bir eklenti kurmak gerekmez: MP4 kodlayıcı modun içindedir.

## Kurulum

1. **GenMC PC Launcher > Modlar** sayfasında "GenMC Replay" ara ve **Yükle**'ye bas.
2. Elle kurmak için [son sürümden](https://github.com/GenMC-tr/genmc-replay-mod/releases/latest) `genmc_replay.hmod`
   dosyasını indir, oyun klasöründeki `horizon-mods` klasörüne koy ve oyunda **Seçenekler > Modlar** sayfasında aç.

**Android:** dokunmatik ön izleme aynı kaynaktan derlenir, ancak bugünkü Android oyununun motorunda tekrar desteği olmadığı
için **henüz çalışmaz**. Nedeni ve gerekenler: [docs/ANDROID.md](docs/ANDROID.md)

## Kullanım

- **Kayıt** dünyaya girince kendiliğinden başlar (ayarlardan kapatılır). `F7` başlatır ve durdurur, `M` olay işareti
  koyar. Kayıtlar `recordings/` klasöründe `.mcpr` olarak durur ve oyunun kendi gizlilik süzgecinden geçer: sohbet kaydedilmez.
- **Kayıtları izle** düğmesi (ana menü ve duraklatma menüsü) veya `F8` listeyi açar: izle, yeniden adlandır, sil, kes / böl,
  klasörü aç. Birden çok kaydı silmek için sağlarındaki kutuları işaretle.
- **Kaydı açma ve kapatma:** listedeki **Otomatik** düğmesi kendiliğinden kaydı kapatır. Duraklatma menüsü kaydı başlatır,
  durdurur ve duraklatır.
- **Kes / böl** başı, sonu ve aradaki bölümleri çıkarır veya kaydı parçalara ayırır. Yeni kayıt oluşur, eskisi değişmez.
- Dosyayı silme, adlandırma ve kesme GenMC oyununun **26.4.1-3** sürümünü ister. Eski oyunda **Sil** yalnız listeden kaldırır,
  yeni ad yalnız listede görünür, **Kes / böl** kapalıdır.
- Sunucudayken tekrar açılmaz: önce sunucudan ayrıl, sonra ana menüde **Kayıtları izle**'ye bas.
- **Kasma olursa** ayarlardan **Performans sayaçlarını göster**'i aç: kayıtlı ve kayıtsız FPS'i yan yana yazar.
- **Tekrarda** `W A S D`, `Boşluk` ve `Shift` ile uç. Sağ tuşu basılı tut veya `T`'ye bas, fareyle bak. Tekerlek hızı
  değiştirir. Bir varlığa sağ tıklayınca onun gözünden izlersin.
- **Kamera yolu:** `I` konum, `O` zaman, `U` ikisini birden ekler. En az iki konum ve iki zaman karesi gerekir. Üstteki çizgi
  tekrarın zamanı, alttaki videonun zamanıdır. Kareyi sürükle, çift tıklayıp düzenle, `Delete` ile sil, `Ctrl+Z` ile geri al.
- **Video:** `R` ile ayarları aç, **Oluştur**'a bas. Oyun penceresi videoyu gösterir, ilerleme pencere başlığındadır.
  `Esc` duraklatır; oradan iptal edilir ve biten kareler saklanır.

| Tuş | İş | Tuş | İş |
| --- | --- | --- | --- |
| `P` | Oynat / duraklat | `V` | Çizelgeyi eşitle |
| `X` | Kayıtlı kamera yolları | `H` | Yol önizlemesi |
| `C` | Anahtar kareleri temizle | `J` `L` `K` | Kamerayı yatır, sıfırla |
| `B` | Oyuncu listesi | `Z` | Aydınlatma |
| `N` | Küçük resim | `F8` | Arayüzü gizle / göster |

Tuşlar **Seçenekler > Kontroller**, ayarlar listedeki **Ayarlar** düğmesinde ve **Seçenekler > Modlar > GenMC Replay** sayfasındadır. Aynı işler
`/replay` komutuyla da yapılır (Tab tuşu hepsini gösterir).

### Videolar

Dosyalar oyun klasöründe `horizon-mod-data/genmc_replay/videos/<ad>/` altına yazılır. Yöntemler: normal, stereoskopik 3B,
kübik 360°, eş dikdörtgen 360°, ODS (VR 360° 3B). Biçimler: MP4 (H.264), PNG dizisi, OpenEXR dizisi.

- Oyun bir moda en çok 1 GiB yer verir. Dolunca **Videolar** sayfasından eskileri sil veya başka klasöre taşı.
- Uzun videolar 56 MiB'lık parçalara bölünür. Birleştirmek için: `ffmpeg -f concat -i parts.txt -c copy video.mp4`
- Oyun penceresinden büyük çözünürlükler birkaç görüntüden birleştirilir. Pencere ne kadar büyükse o kadar hızlı olur.
- HUD'lu video için pencere, video kadar büyük olmalı ve yöntem "normal" seçilmelidir.

## ReplayMod'dan farklar

Oyunun mod arayüzünde karşılığı olmayanlar:

| ReplayMod | Burada |
| --- | --- |
| Listeden birçok kaydı topluca videoya çevirme | Yok; her tekrarın yolu kendi içinden kuyruğa eklenir |
| Hızlı mod (Quick Mode) | Yok |
| Derinlik haritası, saydam arka plan, Blender | Yok |
| WebM, kayıpsız MKV, özel FFmpeg komutu | Yok; PNG dizisinden FFmpeg ile üretilebilir |
| YouTube'a yükleme | Yok |
| Varlıkların kare arası hareketi | Video oluştururken saniyede 20 adımla ilerler; dünya ve kamera her karede hareket eder |

Ayrıntılar: [docs/PARITY.md](docs/PARITY.md)

## Uyumluluk ve derleme

Mod, oyunun `0ee5716f88bfaa425dfff7755b64244b5e99f17d` derlemesinin (nightly 2026-12-28, 26.4.1) mod arayüzüne göre
derlenir (`Cargo.toml`, `[package.metadata.horizon] sdk`). Arayüz değişirse oyun modu yüklemez ve nedenini Modlar sayfasında yazar.

```sh
cargo install --locked --git https://github.com/horizon-rust/horizon --rev 0ee5716f88bfaa425dfff7755b64244b5e99f17d cargo-horizon-mod
cargo horizon-mod build --wasm   # target/horizon-mod/genmc_replay.hmod
cargo test                       # FFmpeg gerekir: kodlayıcı ona karşı sınanır
```

`v1.2.3` etiketi itilince GitHub Actions sürümü yayınlar.

## Lisans

GPL-3.0-or-later. Kaynaklar ve atıflar: [NOTICE.md](NOTICE.md)

---

<a id="english"></a>

## English

Record, replay, fly a camera through it and render videos, for the game GenMC PC Launcher installs (Java 26.4.1). An
unofficial Rust port of [ReplayMod](https://www.replaymod.com/) 2.6.28. There is no FFmpeg or other add-on to install:
the MP4 encoder is part of the mod.

**Install:** search "GenMC Replay" on the launcher's **Mods** page. By hand: put `genmc_replay.hmod` from the
[latest release](https://github.com/GenMC-tr/genmc-replay-mod/releases/latest) in the game folder's `horizon-mods` and
turn it on in **Options > Mods**.

**Android:** a touch preview is built from the same source, but today's Android game can't run it. See
[docs/ANDROID.md](docs/ANDROID.md).

**Use:** recording starts when you join a world (there is a setting). `F7` starts and stops it, `M` sets a marker.
**Watch recordings** in the main or pause menu, or `F8`, opens the list: watch, rename, delete, cut or split, settings.
Deleting, renaming and cutting files needs GenMC's game **26.4.1-3**; an older game only changes the list. In a replay, fly with `W A S D`, Space and Shift; hold the right button or press `T` to look; right-click
an entity to see through its eyes. `I`, `O` and `U` add position, time and both keyframes. `R` opens the render settings.
`/replay` does the same from chat.

**Videos** are written to `horizon-mod-data/genmc_replay/videos/<name>/` in the game folder: MP4 (H.264), PNG or OpenEXR, as
default, stereoscopic, cubic, equirectangular or ODS pictures. The game gives a mod 1 GiB; move old videos out when it is
full. Long videos come in 56 MiB parts: join them with `ffmpeg -f concat -i parts.txt -c copy video.mp4`.

**Not the same as ReplayMod:** there is no Quick Mode, rendering of several recordings at once from the list, depth map, alpha, Blender export, WebM,
lossless MKV, custom FFmpeg command or YouTube upload, and in a rendered video entities move in 20 steps a second while the
world and camera move every frame. See [docs/PARITY.md](docs/PARITY.md).

**Licence:** GPL-3.0-or-later; see [NOTICE.md](NOTICE.md).
