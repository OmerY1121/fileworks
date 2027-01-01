# Fileonaut

**Two folders, one window.** Keep your project on the left and your backup on the right. Compare folders, collect files in a basket and see how much space will remain before you copy.

**Free on GitHub** · [Download the 1.0.0 source ZIP](https://github.com/OmerY1121/fileworks/releases/download/v1.0.0/Fileonaut-1.0.0-source.zip) · [Release notes](https://github.com/OmerY1121/fileworks/releases/tag/v1.0.0) · [Türkçe](#türkçe)

**Support development** · After Microsoft Store approval, you’ll be able to buy Fileonaut for a one-time **$1.99** in the US. The Store handles installation and updates. Both editions include the same file tools, with no subscription. Local prices may vary.

![Two folders, one window.](images/windows-dark.png)

<details>
<summary>Browse the same folders in light mode</summary>

![Browse the same folders in light mode](images/windows-light.png)

</details>

Press **Space** for a preview, **Ctrl+F** to filter a folder or **Ctrl+Shift+T** to reopen the last tab.

<details>
<summary>Rename a whole photo shoot</summary>

Select the photos, press **F2** and type `Coast-`. Choose **Preview changes** to check each name.

</details>

<details>
<summary>Check available space before copying</summary>

Drag a file to **Copy** on the Dock. Check its destination and the estimated free space.

</details>

## Current version

1.0.0

## Building from source

The desktop app uses Tauri 2. Both the app and the command-line tools use the Rust core. The core also runs on Linux.

From the repository root, use a current stable Rust toolchain and Cargo. The following commands build the CLI and list duplicate PDFs under the current folder.

```sh
cargo build --locked --release
cargo run --locked -- duplicates . --ext pdf
```

For the desktop app, install the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your platform, then run the following command.

```sh
cargo run --locked --manifest-path desktop/src-tauri/Cargo.toml
```

Release signing keys are kept outside this repository. The [file operations guide](docs/file-operations.md) covers archive recovery, paused transfers and the limits of undo. See [development](docs/development.md), [architecture](docs/architecture.md) and [testing](docs/ci-validation.md) for more on the code.

## License

Proprietary software. All rights reserved.

### Coming from FileWorks 0.10.4?

This release contains source code. It does not install over FileWorks. Finish queued work and back up recovery data before switching versions. The Store edition keeps its own settings and history.

[Report a problem](https://github.com/OmerY1121/fileworks-releases/issues/new/choose) · [Privacy notice](https://github.com/OmerY1121/fileworks/blob/main/PRIVACY.md) · [Previous Windows beta](https://github.com/OmerY1121/fileworks-releases/releases/tag/v0.10.4)

## Türkçe

**İki klasör, tek pencere.** Solda projeniz, sağda yedeğiniz. İki klasörü karşılaştırın, farklı klasörlerden dosyaları sepette toplayın ve hedef diskte ne kadar yer kalacağını kopyalamadan önce görün.

**GitHub’da ücretsiz** · [1.0.0 kaynak kodunu indir](https://github.com/OmerY1121/fileworks/releases/download/v1.0.0/Fileonaut-1.0.0-source.zip) · [Sürüm notları](https://github.com/OmerY1121/fileworks/releases/tag/v1.0.0)

**Geliştirmeye destek** · Microsoft Store onayından sonra Fileonaut’u mağazadan tek seferlik **1,99 ABD dolarına** satın alabilirsiniz. Kurulumu ve güncellemeleri mağaza yönetir. İki sürümde de aynı dosya araçları bulunur. Abonelik yoktur. Yerel fiyatlar değişebilir.

![İki klasör, tek pencere.](images/windows-dark.png)

<details>
<summary>Aynı klasörleri açık temada inceleyin</summary>

![Aynı klasörleri açık temada inceleyin](images/windows-light.png)

</details>

**Boşluk** ile dosyayı önizleyin. **Ctrl+F** ile klasörü filtreleyin. **Ctrl+Shift+T** ile son sekmeyi geri açın.

<details>
<summary>Bir çekimin tüm fotoğraflarını adlandırın</summary>

Fotoğrafları seçip **F2** tuşuna basın. `Coast-` yazıp **Değişiklikleri önizle** seçeneğiyle yeni adları kontrol edin.

</details>

<details>
<summary>Kopyalamadan önce diskteki alanı kontrol edin</summary>

Bir dosyayı Dock’taki **Kopyala** simgesine sürükleyin. Hedefi ve tahmini boş alanı kontrol edin.

</details>

### Kaynak koddan derleme

Masaüstü uygulaması Tauri 2 kullanıyor. Uygulama ve komut satırı araçları aynı Rust kodunu kullanıyor. Çekirdek Linux’ta da çalışıyor.

Güncel kararlı Rust sürümü ve Cargo ile depo dizininde şu komutları çalıştırın. İlk komut uygulamanın komut satırı sürümünü derler. İkincisi, açık klasörde ve alt klasörlerde aynı içeriğe sahip PDF dosyalarını listeler.

```sh
cargo build --locked --release
cargo run --locked -- duplicates . --ext pdf
```

Masaüstü uygulaması için [Tauri’nin gerektirdiği araçları](https://v2.tauri.app/start/prerequisites/) kurduktan sonra şu komutu çalıştırın.

```sh
cargo run --locked --manifest-path desktop/src-tauri/Cargo.toml
```

Yayımlanan sürümlerin imza anahtarları depoda yer almaz. [Dosya işlemleri kılavuzu](docs/file-operations.md), [geliştirme notları](docs/development.md), [mimari](docs/architecture.md) ve [test yönergeleri](docs/ci-validation.md) İngilizcedir.

### Lisans

Fileonaut’un tüm hakları saklıdır.

### FileWorks 0.10.4 kullanıyorsanız

Bu sürüm kaynak kodu içerir. ZIP dosyası mevcut kurulumu güncellemez. Geçişten önce bekleyen işlemleri bitirin ve kurtarma kayıtlarınızı yedekleyin. Store sürümü ayarlarını ve geçmişini ayrı tutar.

[Sorun bildir](https://github.com/OmerY1121/fileworks-releases/issues/new/choose) · [Gizlilik bildirimi](https://github.com/OmerY1121/fileworks/blob/main/PRIVACY.md) · [Önceki Windows betası](https://github.com/OmerY1121/fileworks-releases/releases/tag/v0.10.4)
