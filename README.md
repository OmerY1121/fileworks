# FileWorks

[**Windows downloads**](https://github.com/OmerY1121/fileworks-releases) · [Türkçe](#türkçe) · [Changelog](CHANGELOG.md) · [Report a bug](https://github.com/OmerY1121/fileworks-releases/issues/new/choose)

FileWorks is a dual-pane file manager for Windows. I wanted to compare folders, unpack archives and find duplicate files without switching between programs. Some of the buttons and icons take their cues from Android Gingerbread and Jelly Bean.

![FileWorks 0.10.4 with the project folder on the left and the backup drive on the right](images/files.png)

Press **Space** to preview a selected file, **Ctrl+F** to filter the current folder or **Ctrl+Shift+T** to reopen a closed tab. To rename several files, select them and press **F2**. You can review each new name before applying it.

## Current version

0.10.4

The Windows installer is a public beta. It needs an internet connection for activation and periodic checks. See the [beta terms and privacy notice](https://github.com/OmerY1121/fileworks-releases/blob/main/TERMS.md) before installing. Test file operations on copies. Some operations cannot be fully undone.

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

## Türkçe

[**Windows sürümünü indir**](https://github.com/OmerY1121/fileworks-releases) · [Sürüm notları](CHANGELOG.md) · [Sorun bildir](https://github.com/OmerY1121/fileworks-releases/issues/new/choose)

FileWorks, Windows için çift panelli bir dosya yöneticisi. Klasörleri karşılaştırırken, arşiv açarken ya da aynı dosyanın kopyalarını ararken sürekli program değiştiriyordum. FileWorks’ü bu işleri tek yerde yapabilmek için yazmaya başladım. Bazı düğme ve simgelerde Android’in Gingerbread ve Jelly Bean döneminden esinlendim.

Seçtiğiniz dosyayı önizlemek için **Boşluk**, açık klasördeki listeyi filtrelemek için **Ctrl+F**, kapattığınız sekmeyi geri açmak için **Ctrl+Shift+T** tuşlarına basın. Birden fazla dosyayı seçip **F2** ile adlarını topluca değiştirebilirsiniz. Onaylamadan önce yeni adları tek tek görebilirsiniz.

Windows için 0.10.4 sürümü açık betada. İlk etkinleştirme ve sonraki doğrulamalar için internet bağlantısı gerekir. Kurmadan önce [beta koşullarını ve gizlilik bildirimini](https://github.com/OmerY1121/fileworks-releases/blob/main/TERMS.md) okuyun. Bazı işlemler tamamen geri alınamadığı için ilk denemelerinizi kopyalar üzerinde yapın.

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

FileWorks’ün tüm hakları saklıdır.
