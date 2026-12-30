# FileWorks

[**Download 0.10.4 beta for Windows x64**](https://github.com/OmerY1121/fileworks-releases/releases/tag/v0.10.4) · [Türkçe](#türkçe) · [Source code](https://github.com/OmerY1121/fileworks)

FileWorks is a dual-pane file manager for Windows 10 and 11. Open a project on the left and a backup drive on the right to compare the two folders before copying anything. You can also look inside archives, find duplicate files and rename a group of photos at once.

![FileWorks 0.10.4 showing a project folder and an archive drive side by side](https://raw.githubusercontent.com/OmerY1121/fileworks-releases/main/images/files.png)

<details>
<summary>How to rename several photos at once</summary>

Select the photos, press **F2** and enter a prefix like `Coast-`. Choose **Preview changes** to see the new names before adding the job to the queue.

![Preview of three photos renamed Coast-001.jpg through Coast-003.jpg](https://raw.githubusercontent.com/OmerY1121/fileworks-releases/main/images/rename.png)

</details>

## Before you install

The beta is free to try and requires an internet connection for activation and renewal. The 60-day beta period is the same for everyone. Reinstalling won’t restart it. You can work offline for up to 14 days after each check or until the beta ends, whichever comes first. After that, this build switches to the Free plan unless you have a paid licence.

Cloudflare handles licence checks. Your IP address and a device identifier may be processed abroad. File names, paths and contents stay off the licence server.

Read the [terms and privacy notice](https://github.com/OmerY1121/fileworks-releases/blob/main/TERMS.md) and make a backup before trying file operations. Some Windows operations are still limited while testing continues.

1. On the [release page](https://github.com/OmerY1121/fileworks-releases/releases/tag/v0.10.4), download `FileWorks-setup.exe` and `SHA256SUMS.txt` from **Assets**. FileWorks uses the JSON file to check for updates.
2. Open PowerShell in the download folder and run `Get-FileHash .\FileWorks-setup.exe -Algorithm SHA256`. Compare the result with the installer entry in `SHA256SUMS.txt`. Stop if they differ.
3. Run the installer for your Windows account. You can choose English or Turkish. Setup may need to download WebView2. Windows may show an unknown publisher warning. Leave your security settings on.

For updates, open **Settings → Signed updates → Pre-release → Check for updates**. If verification fails, keep your current installation. Keep the `.fw.sig` file next to the app. Finish any pending jobs before uninstalling from **Windows Settings → Apps**.

## Feedback

[Report a problem](https://github.com/OmerY1121/fileworks-releases/issues/new/choose) with your FileWorks version, the steps you took and what happened. Issues are public. Leave out personal details, file paths, logs and licence codes. For security or privacy questions, email [fileworks.support@gmail.com](mailto:fileworks.support@gmail.com) without attachments.

## Türkçe

[**Windows x64 için 0.10.4 beta sürümünü indir**](https://github.com/OmerY1121/fileworks-releases/releases/tag/v0.10.4) · [Kaynak kodu](https://github.com/OmerY1121/fileworks) · [Koşullar ve gizlilik](https://github.com/OmerY1121/fileworks-releases/blob/main/TERMS.md)

FileWorks, Windows 10 ve 11 için çift panelli bir dosya yöneticisidir. Solda proje klasörünüzü, sağda yedek diskinizi açıp kopyalamadan önce iki klasörü karşılaştırabilirsiniz. Arşivlerin içine bakabilir, aynı dosyanın diğer kopyalarını bulabilir ve birden fazla fotoğrafın adını tek seferde değiştirebilirsiniz.

<details>
<summary>Birden fazla fotoğrafın adı nasıl değiştirilir?</summary>

Fotoğrafları seçip **F2** tuşuna basın. Ad ön eki olarak örneğin `Coast-` yazın. İşlemi sıraya eklemeden önce yeni adları görmek için **Değişiklikleri önizle** düğmesine basın.

![Üç fotoğrafın yeni adlarını gösteren önizleme](https://raw.githubusercontent.com/OmerY1121/fileworks-releases/main/images/rename.png)

</details>

### Kurulum

Beta ücretsizdir. İlk etkinleştirme ve sonraki doğrulamalar için internet gerekir. 60 günlük beta süresi herkes için ortaktır. Yeniden kurmak süreyi başa almaz. Her doğrulamadan sonra en fazla 14 gün çevrimdışı çalışabilirsiniz. Beta daha önce biterse bu süre de o gün sona erer. Beta sonunda ücretli lisansınız yoksa Free paketine geçersiniz.

Lisans doğrulaması Cloudflare üzerinden yapılır. IP adresiniz ve cihazınıza ait bir tanımlayıcı yurt dışında işlenebilir. Dosya adları, yolları ve içerikleri lisans sunucusuna gönderilmez.

Kurulumdan önce [koşulları ve gizlilik bildirimini](https://github.com/OmerY1121/fileworks-releases/blob/main/TERMS.md) okuyun. İlk denemelerinizi dosyalarınızın kopyalarıyla yapın. Testler sürdüğü için bazı Windows işlemleri sınırlıdır.

1. [Sürüm sayfasında](https://github.com/OmerY1121/fileworks-releases/releases/tag/v0.10.4) **Assets** bölümünden `FileWorks-setup.exe` ve `SHA256SUMS.txt` dosyalarını indirin. JSON dosyasını uygulama güncelleme sırasında kullanır.
2. İndirdiğiniz klasörde PowerShell’i açıp `Get-FileHash .\FileWorks-setup.exe -Algorithm SHA256` komutunu çalıştırın. Sonuç `SHA256SUMS.txt` içindeki kurulum dosyasının özetiyle eşleşmiyorsa kurulumu durdurun.
3. Kurulum dosyasını çalıştırıp Türkçe veya İngilizceyi seçin. FileWorks yalnızca kendi Windows hesabınıza kurulur. WebView2 eksikse kurulum internet bağlantısı isteyebilir. Windows bilinmeyen yayıncı uyarısı verebilir. Güvenlik ayarlarını açık tutun.

Güncellemek için **Ayarlar → İmzalı güncellemeler → Ön sürüm → Güncellemeleri denetle** yolunu izleyin. Doğrulama başarısız olursa mevcut sürümü kullanmaya devam edin. Uygulamanın yanındaki `.fw.sig` dosyasını silmeyin. FileWorks’ü kaldırmak için bekleyen işlemleri tamamlayıp **Windows Ayarları → Uygulamalar** bölümünü açın.

### Geri bildirim

[Sorun bildirirken](https://github.com/OmerY1121/fileworks-releases/issues/new/choose) kullandığınız sürümü, hangi adımları izlediğinizi ve ne olduğunu yazmanız yeterli. Bildirimler herkese açıktır. Kişisel bilgilerinizi, dosya yollarını, günlükleri ve lisans kodlarını paylaşmayın. Güvenlik veya gizlilikle ilgili konularda [fileworks.support@gmail.com](mailto:fileworks.support@gmail.com) adresine ek göndermeden yazabilirsiniz.
