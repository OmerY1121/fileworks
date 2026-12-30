# FileWorks · Windows x64 beta

[Download / İndir](https://github.com/OmerY1121/fileworks-releases/releases) · [Terms and privacy / Koşullar ve gizlilik](https://github.com/OmerY1121/fileworks-releases/blob/HEAD/TERMS.md) · [Feedback / Geri bildirim](https://github.com/OmerY1121/fileworks-releases/issues/new/choose)

## Türkçe

FileWorks dosyaları yerel olarak düzenler, klasörleri karşılaştırır ve teslim paketleri hazırlar. Beta ücretsizdir. Hesap veya kart gerekmez. Tüm paketler denemeye açıktır. Beta erişimi kalıcı ücretli lisans sağlamaz.
FileWorks ücretsiz betada Cloudflare’ı yalnızca lisans doğrulaması ve bu hizmetin kötüye kullanımını önlemek için kullanır. Dosya adlarınız, yollarınız ve içerikleriniz lisans sunucusuna gönderilmez.

İlk beta doğrulaması internet ister. Ortak 60 günlük süre kurulumla sıfırlanmaz. Çevrimdışı erişim son kontrolden sonra en fazla 14 gün sürer ve beta bitişini aşmaz. Sonrasında aynı kurulum Free veya geçerli lisansınızla çalışır.

1. Windows 10/11 x64 ve WebView2 gerekir. WebView2 eksikse kurulum internet isteyebilir. Önce koşulları okuyun ve yedek alın. İlk denemeleri örnek dosyalarda yapın.
2. En yeni beta sürümünden FileWorks-setup.exe ve SHA256SUMS.txt dosyalarını indirin. İndirilenler klasöründe PowerShell ile aşağıdaki komutu çalıştırın. Özeti aynı sürümün EXE satırıyla karşılaştırın.
3. Özet uyuşmazsa durun. Kurulum kullanıcı hesabınıza yapılır. Windows bilinmeyen yayıncı uyarısı verebilir. Güvenlik ayarlarını kapatmayın.
4. Güncellemek için Settings → Signed updates → Pre-release → Check for updates yolunu izleyin. Doğrulama başarısızsa mevcut kurulumu koruyun. Uygulama açılmazsa aynı sürümün doğrulanmış yükleyicisiyle tekrar kurun. .fw.sig dosyasını silmeyin.
5. Kaldırmak için Windows Ayarları → Uygulamalar → FileWorks → Kaldır yolunu izleyin. Bekleyen işleri önce tamamlayın.

**Sık sorulanlar** Kurulumda Türkçe veya İngilizce seçin. Uygulama dilini Ayarlar → Dil bölümünden değiştirip yeniden başlatın. Bazı Windows işlemleri doğrulama tamamlanana kadar kısıtlı olabilir. Geri bildirimler herkese açıktır. Dosya, dizin yolu, log, kişisel bilgi veya lisans kodu paylaşmayın. İlk mesajınızda sürümü ve sorunu yazmanız yeterli. Ek göndermeyin. Özel destek ve güvenlik bildirimleri için fileworks.support@gmail.com adresini kullanın.

```powershell
Get-FileHash .\FileWorks-setup.exe -Algorithm SHA256
```

## English

FileWorks organizes files locally, compares folders and prepares delivery packages. The beta unlocks all plans for evaluation without an account or payment. It grants no permanent paid licence.
FileWorks uses Cloudflare in the free beta only to verify licences and protect that service from abuse. File names, paths and contents are never sent to the licence server.

Initial beta verification requires internet. Reinstalling never resets the shared 60-day window. Offline access lasts up to 14 days after verification and ends with the beta at the latest. The same installation continues on Free or your licensed plan.

1. Use Windows 10/11 x64 with WebView2. Setup may need internet access to install WebView2. Read the terms, back up your data and start with sample copies.
2. Download FileWorks-setup.exe and SHA256SUMS.txt from the same beta release. Run the PowerShell command above in Downloads. Compare the hash with the installer line.
3. Stop on a mismatch. Setup installs for the current user. Windows may report an unknown publisher. Keep security protections enabled.
4. In Settings → Signed updates choose Pre-release and Check for updates. If verification fails, keep your current installation. If startup fails, reinstall from the verified installer for the same version. Keep the .fw.sig file beside the application.
5. Finish pending jobs before uninstalling via Windows Settings → Apps → FileWorks → Uninstall.

**FAQ and limitations** Select English or Turkish at setup. Change the app language in Settings → Language and restart. Some native actions may be restricted pending validation. Issues are public. Omit files, paths, logs, personal details and licence codes. Start with the version and a description, without attachments. For private support or security reports email fileworks.support@gmail.com.
