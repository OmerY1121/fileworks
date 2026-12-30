"use strict";

// Shared by the desktop app and the public beta package.
const fileWorksLegal = {
    tr: [
        ["Kullanım koşulları", [
            "FileWorks 0.10.5 ücretsiz Windows beta sürümüdür. Yayıncı ve veri sorumlusu Ömer Yiğit Kartal’dır (Türkiye). Destek ve gizlilik başvuruları için fileworks.support@gmail.com adresini kullanın.",
            "Koşulları kabul ettiğinizde, yetkili olduğunuz cihazlarda ve dosyalarda yazılımı denemek için size kişisel, devredilemez ve münhasır olmayan kullanım hakkı verilir. Yazılım üzerindeki haklar sahiplerinde kalır. Kanuni haklarınız ve üçüncü taraf lisansları saklıdır. Koşulları kabul etmiyorsanız çıkın. Dilediğiniz zaman uygulamayı kaldırabilirsiniz.",
            "Kopyalama, taşıma, üzerine yazma veya birleştirme öncesinde hedefleri kontrol edin ve bağımsız yedek alın. Güç kesintisi, donanım arızası ve başka programların müdahalesi veri kaybına neden olabilir. Kurtarma her durumda mümkün olmayabilir. Bu uyarılar kanuni tüketici haklarını ve sınırlandırılamayan sorumlulukları ortadan kaldırmaz.",
            "Hesap, kart veya ödeme gerekmez. Beta sonunda ücret alınmaz. Destek için kart bilgisi, lisans kodu veya özel dosya göndermeyin.",
            "Üçüncü taraf bileşenlerinin kendi lisansları geçerlidir. Bağımlılık listesi derleme araçlarını ve platforma özgü paketleri de içerir."
        ]],
        ["KVKK ve gizlilik bildirimi", [
            "Dosyalarınız bilgisayarınızda işlenir. Dosya adları, yolları ve içerikleri lisans sunucusuna gönderilmez. Veri sorumlusu Ömer Yiğit Kartal (Türkiye). İletişim için fileworks.support@gmail.com adresine yazabilirsiniz.",
            "Bilgisayarınızda ne kalır? Tercihler, dosya yollarını içerebilen işlem geçmişi, kurtarma günlükleri, lisans bilgileri ve kabul kaydı (metin sürümü, dil ve zaman) silinene veya yenilenene kadar saklanabilir. Uygulamayı kaldırınca bu kayıtlar kalabilir. Bekleyen işlemlerin kurtarma günlüklerini silmeyin.",
            "Cloudflare ne zaman devreye girer? FileWorks ücretsiz betada Cloudflare’ı yalnızca lisans doğrulaması ve bu hizmeti kötüye kullanımdan korumak için kullanır. Koşulları kabul edip devam ettiğinizde beta erişiminiz otomatik kontrol edilir. Bu bildirimi okuduğunuzu belirtmeniz açık rıza anlamına gelmez.",
            "İlk kontrolde ve yenilemelerde uygulama HTTPS isteğinin gövdesinde yalnızca FileWorks’e özgü cihaz özetini ve ortak beta başlangıç zamanını gönderir. Cloudflare bağlantı sırasında IP adresinizi görür. Sunucu imzalı bir erişim belgesi döndürür.",
            "Aşırı istekleri sınırlamak için Cloudflare D1’de istek zamanı ve IP adresiyle cihaz özetinden ayrı ayrı üretilen anahtarlı özetler tutulur. Bu özetler takma adlı verilerdir. Sayaçlar 15 dakikalık dönemleri kapsar. Temizlik 15 dakikada bir çalışır, kesintilerde gecikebilir. Bu süreler sağlayıcı günlüklerini ve yedeklerini kapsamaz. Cloudflare D1 ücretsiz planında son 7 günün veritabanı durumları geri yüklenebilir. Beta kontrolü cihaz özetini ücretli lisans tablosuna kaydetmez.",
            "GitHub ne görür? İndirme, güncelleme kontrolü ve sorun bildirimi sırasında GitHub IP adresinizi ve bağlantı bilgilerinizi işleyebilir. GitHub Issues herkese açıktır. Bildirimlerden kişisel bilgileri, dosya yollarını ve lisans kodlarını çıkarın.",
            "Destek için önce sorunu yazıyla anlatın. Dosya, ekran görüntüsü, lisans kodu veya parola göndermeyin. Adresiniz ve mesajınız size yanıt vermek için Gmail üzerinden işlenir.",
            "Destek yazışmalarını ve eklerini talebiniz kapandıktan 90 gün sonra posta kutusundan sileriz. Yasal zorunluluk veya süren bir uyuşmazlık varsa yalnızca gerekli kayıtları gereken süre boyunca saklarız. Bu süre sağlayıcı yedeklerini ve herkese açık GitHub bildirimlerini kapsamaz.",
            "Veriler nerede işlenir? Cloudflare lisans isteklerini, Google destek yazışmalarını Türkiye veya yaşadığınız ülke dışında işleyebilir. GitHub indirme ve güncelleme isteklerini ABD ve diğer ülkelerde işleyebilir. Bu hizmetlerin veri işleme koşulları hakkında bilgi almak için fileworks.support@gmail.com adresine yazabilirsiniz.",
            "İşleme nedenleri nelerdir? Beta erişimini otomatik doğrulamak için sözleşmenin ifasına (KVKK m.5/2-c, uygulanıyorsa GDPR m.6/1-b), aşırı istekleri önlemek için haklarınızı gözeterek meşru menfaate (KVKK m.5/2-f, uygulanıyorsa GDPR m.6/1-f) dayanılır. Erişim kararında hata olduğunu düşünüyorsanız bir kişinin incelemesini isteyebilirsiniz.",
            "KVKK m.11 kapsamında işleme durumunu, amaç ve amaca uygun kullanımı, yurt içi ve dışındaki alıcıları öğrenme, bilgi, düzeltme, şartları varsa silme veya yok etme, işlemlerin alıcılara bildirilmesini isteme, yalnızca otomatik analizle aleyhinize oluşan sonuca itiraz ve hukuka aykırı işlemeden doğan zararın giderilmesini talep haklarınız vardır. Yukarıdaki iletişim kanallarından başvuru usulünü öğrenebilirsiniz. Usulüne uygun KVKK başvuruları en geç 30 gün içinde yanıtlanır. Kurula şikâyet hakkınız saklıdır.",
            "GDPR uygulanıyorsa koşulları kapsamında erişim, düzeltme, silme, kısıtlama, taşınabilirlik, meşru menfaate dayalı işlemeye itiraz ve yetkili denetim makamına şikâyet haklarınız vardır."
        ]],
        ["Beta koşulları", [
            "Ortak beta süresi 60 gündür. İlk doğrulama için internet gerekir. İmzalı erişim en fazla 14 gün çevrimdışı geçerlidir ve beta bitişini aşamaz. Süre dolunca aynı kurulum Free veya geçerli lisansınızla devam eder.",
            "Beta derlemesinde paket özellikleri ödeme ve hesap gerektirmeden denenebilir. Beta özellikleri değişebilir. Deneme erişimi gelecekte ücretli lisans hakkı sağlamaz. Tek kopyası olan veya kritik dosyalarla deneme yapmayın. Sorun bildiriminde dosya içeriklerini, aktivasyon kodlarını ve kişisel bilgileri paylaşmayın.",
            "Geç katılım ve yeniden kurulum süreyi uzatmaz. Doğrulama yenilenemezse çevrimdışı süre sonunda beta hakları durur. Free ve kurtarma kullanılabilir. Erişim sona erdiği için dosyalarınız silinmez. Güvenlik kontrolleri bazı Windows işlemlerini sınırlayabilir."
        ]]
    ],
    en: [
        ["Terms of use", [
            "FileWorks 0.10.5 is a free Windows beta. The publisher and data controller is Ömer Yiğit Kartal (Türkiye). Contact fileworks.support@gmail.com for support or privacy requests.",
            "By accepting these terms you receive a personal, non-transferable, non-exclusive licence to evaluate the software on devices and files you are authorised to manage. Rights remain with their owners. Statutory rights and third-party licences remain in effect. Exit if you do not accept. You can uninstall at any time.",
            "Review targets and keep independent backups before copying, moving, overwriting or merging. Power loss, hardware failure or competing writes can cause data loss. Recovery may be incomplete. These warnings do not exclude mandatory consumer remedies or liability that cannot legally be limited.",
            "No account, card or payment is required. You will not be charged when the beta ends. Do not send card details, licence codes or private files to support.",
            "Third-party components retain their own licences. The dependency list includes build tools and platform-specific packages."
        ]],
        ["Privacy notice and Turkish data protection law", [
            "Your files are processed on your computer. File names, paths and contents are never sent to the licence server. The data controller is Ömer Yiğit Kartal (Türkiye). You can reach me at fileworks.support@gmail.com.",
            "What stays on your computer? Preferences, history that may include paths, recovery journals, licence details and the acceptance record (version, language and time) may remain until deleted or replaced. Uninstalling may leave records behind. Keep recovery journals for pending operations.",
            "When does FileWorks contact Cloudflare? The free beta uses Cloudflare only to verify licences and protect that service from abuse. FileWorks automatically checks access when you accept the terms and continue. Acknowledging this notice does not give consent.",
            "During initial verification and renewals, the HTTPS request body contains only a FileWorks-specific device digest and the shared beta start time. Cloudflare sees your IP address when you connect. The server returns a signed access receipt.",
            "To limit excessive requests, Cloudflare D1 stores a timestamp and separate keyed hashes of the IP address and device digest. These hashes are pseudonymous. Counters cover 15-minute windows. Cleanup runs every 15 minutes and may be delayed by outages. These intervals do not cover provider logs or backups. The Cloudflare D1 free plan allows database recovery for the past 7 days. Beta checks do not store the device digest in the paid licence table.",
            "What does GitHub see? GitHub may process your IP address and connection details during downloads, update checks and issue reporting. GitHub Issues are public. Remove personal details, paths and licence codes before posting.",
            "For support, start with a written description. Do not send files, screenshots, licence codes or passwords. Your address and message are processed through Gmail to respond to your request.",
            "We delete support correspondence and attachments from the mailbox 90 days after your request is closed. If required by law or needed for an ongoing dispute, we keep only necessary records for as long as required. This period does not cover provider backups or public GitHub issues.",
            "Where is data processed? Cloudflare may process licence requests and Google may process support correspondence outside Türkiye or your country of residence. GitHub may process downloads and update requests in the US and other countries. For information about how these services handle data, contact fileworks.support@gmail.com.",
            "Why is data processed? Automated beta access checks rely on contractual necessity (KVKK Article 5(2)(c) and, where applicable, GDPR Article 6(1)(b)). Preventing excessive requests relies on legitimate interests balanced against your rights (KVKK Article 5(2)(f) and, where applicable, GDPR Article 6(1)(f)). You can ask for human review of an incorrect access decision.",
            "Under Article 11 of Turkish Law No. 6698 you may ask whether and how data is processed, its purposes and use, and domestic and foreign recipients. You may request information, correction, deletion or destruction where applicable, notification of recipients, object to adverse results based solely on automated analysis and seek compensation for unlawful processing. Contact us above for application procedures. Valid applications under Turkish law receive a response within 30 days. You may complain to the Board under applicable procedures.",
            "Where the GDPR applies, you may have rights of access, correction, erasure, restriction, portability, objection to processing based on legitimate interests and complaint to a supervisory authority."
        ]],
        ["Beta terms", [
            "The shared beta lasts 60 days. Initial verification requires internet. Signed offline access lasts up to 14 days and ends with the beta at the latest. The same installation then continues on Free or your valid paid plan.",
            "The beta build offers evaluation access to plan features without payment or an account. Features may change. Testing does not grant a future paid licence. Use disposable copies and keep critical files separate. Remove file contents, codes and personal information from bug reports.",
            "Joining late or reinstalling does not extend the deadline. If renewal fails, beta access stops when offline access expires. Free and recovery remain available. Expiry does not delete your files. Safety checks may restrict some Windows operations."
        ]]
    ]
};
