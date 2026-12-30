# FileWorks · Windows x64

[Download / İndir](https://github.com/OmerY1121/fileworks-releases/releases) · [Terms and privacy / Koşullar ve gizlilik](https://github.com/OmerY1121/fileworks-releases/blob/HEAD/TERMS.md) · [Feedback / Geri bildirim](https://github.com/OmerY1121/fileworks-releases/issues/new/choose)

## English

FileWorks 0.10.5 is free for Windows x64. Compare folders, find duplicate files, manage archives and automate file operations offline. No account, payment or time limit.

1. Use Windows 10/11 x64 with WebView2. Setup may need internet access to install WebView2. Read the terms, back up your data and start with sample copies.
2. Download FileWorks-setup.exe and SHA256SUMS.txt from the same release. Run the PowerShell command above in Downloads. Compare the hash with the installer line.
3. Stop on a mismatch. Setup installs for the current user. Windows may report an unknown publisher. Keep security protections enabled.
4. FileWorks checks GitHub for updates at startup by default. You can turn this off on the welcome screen or in Settings → Signed updates. To check manually, choose Stable and Check for updates. If verification fails, keep your current installation. If startup fails, reinstall from the verified installer for the same version. Keep the .fw.sig file beside the application.
5. Finish pending jobs before uninstalling via Windows Settings → Apps → FileWorks → Uninstall.

**FAQ and limitations** Select English or Turkish at setup. Change the app language in Settings → Language and restart. Some native actions may be restricted pending validation. Issues are public. Omit files, paths, logs, and personal details. Start with the version and a description, without attachments. For private support or security reports email fileworks.support@gmail.com.

```powershell
Get-FileHash .\FileWorks-setup.exe -Algorithm SHA256
```

## Türkçe

FileWorks 0.10.5, Windows x64 için ücretsizdir. Klasörleri karşılaştırabilir, aynı dosyaları bulabilir, arşivleri yönetebilir ve dosya işlemlerini çevrimdışı otomatikleştirebilirsiniz. Hesap, ödeme veya süre sınırı yoktur.

1. Windows 10/11 x64 ve WebView2 gerekir. WebView2 eksikse kurulum internet isteyebilir. Önce koşulları okuyun ve yedek alın. İlk denemeleri örnek dosyalarda yapın.
2. Aynı sürümden FileWorks-setup.exe ve SHA256SUMS.txt dosyalarını indirin. İndirilenler klasöründe PowerShell ile aşağıdaki komutu çalıştırın. Özeti aynı sürümün EXE satırıyla karşılaştırın.
3. Özet uyuşmazsa durun. Kurulum kullanıcı hesabınıza yapılır. Windows bilinmeyen yayıncı uyarısı verebilir. Güvenlik ayarlarını kapatmayın.
4. FileWorks varsayılan olarak açılışta GitHub’da güncelleme arar. Bunu karşılama ekranında veya Ayarlar → İmzalı güncellemeler bölümünde kapatabilirsiniz. Elle kontrol etmek için Ayarlar → İmzalı güncellemeler → Kararlı → Güncellemeleri denetle yolunu izleyin. Doğrulama başarısızsa mevcut kurulumu koruyun. Uygulama açılmazsa aynı sürümün doğrulanmış yükleyicisiyle tekrar kurun. .fw.sig dosyasını silmeyin.
5. Kaldırmak için Windows Ayarları → Uygulamalar → FileWorks → Kaldır yolunu izleyin. Bekleyen işleri önce tamamlayın.

**Sık sorulanlar** Kurulumda Türkçe veya İngilizce seçin. Uygulama dilini Ayarlar → Dil bölümünden değiştirip yeniden başlatın. Bazı Windows işlemleri doğrulama tamamlanana kadar kısıtlı olabilir. Geri bildirimler herkese açıktır. Dosya, dizin yolu, log, veya kişisel bilgi paylaşmayın. İlk mesajınızda sürümü ve sorunu yazmanız yeterli. Ek göndermeyin. Özel destek ve güvenlik bildirimleri için fileworks.support@gmail.com adresini kullanın.
