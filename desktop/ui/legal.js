"use strict";

// Evaluation draft. Review the terms before distribution.
const fileWorksLegal = {
    tr: [
        ["Kullanım koşulları", [
            "FileWorks 0.10.4 ücretsiz Windows beta sürümüdür. Yayıncı ve veri sorumlusu Ömer Yiğit Kartal’dır (Türkiye). Destek ve gizlilik başvuruları için fileworks.support@gmail.com adresini kullanın.",
            "Koşulları kabul ettiğinizde, yetkili olduğunuz cihazlarda ve dosyalarda yazılımı denemek için size kişisel, devredilemez ve münhasır olmayan kullanım hakkı verilir. Yazılım üzerindeki haklar sahiplerinde kalır. Kanuni haklarınız ve üçüncü taraf lisansları saklıdır. Koşulları kabul etmiyorsanız çıkın. Dilediğiniz zaman uygulamayı kaldırabilirsiniz.",
            "Kopyalama, taşıma, üzerine yazma veya birleştirme öncesinde hedefleri kontrol edin ve bağımsız yedek alın. Güç kesintisi, donanım arızası ve başka programların müdahalesi veri kaybına neden olabilir. Kurtarma her durumda mümkün olmayabilir. Bu uyarılar kanuni tüketici haklarını ve sınırlandırılamayan sorumlulukları ortadan kaldırmaz.",
            "Hesap, kart veya ödeme gerekmez. Beta sonunda ücret alınmaz. Destek için kart bilgisi, lisans kodu veya özel dosya göndermeyin.",
            "Üçüncü taraf bileşenlerinin kendi lisansları geçerlidir. Bağımlılık listesi derleme araçlarını ve platforma özgü paketleri de içerir."
        ]],
        ["KVKK ve gizlilik bildirimi", [
            "Veri sorumlusu Ömer Yiğit Kartal’dır (Türkiye). İletişim için fileworks.support@gmail.com adresine yazın. Koşulları kabul edip devam ettiğinizde uygulama beta erişimini otomatik kontrol eder. Bu bildirim verilerinizin nasıl işlendiğini açıklar. Okuduğunuzu belirtmeniz açık rıza anlamına gelmez.",
            "Beta erişimi için ürüne özgü cihaz özeti ve ortak başlangıç zamanı HTTPS ile gönderilir. Sunucu IP adresinizi görür. Cloudflare Workers ve D1, istek sayısını sınırlamak için IP ve istek konusu için ayrı anahtarlı özetler ve zaman damgası tutar. Sayaçlar 15 dakikalık pencere kullanır. Temizlik 15 dakikada bir çalışır ve kesintide gecikebilir. Beta doğrulaması cihaz özetini ücretli lisans tablosuna yazmaz. Bu süreler altyapı sağlayıcısının günlükleri için geçerli değildir.",
            "Uygulama bu verileri doğrulama ve yenileme sırasında otomatik toplar. Erişim sağlamak için sözleşmenin ifasına (KVKK m.5/2-c, uygulanıyorsa GDPR m.6/1-b), hizmeti aşırı isteklerden korumak için temel haklarınızı gözeterek meşru menfaate (KVKK m.5/2-f, GDPR m.6/1-f) dayanılır. Özetler takma adlı verilerdir. Hatalı erişim kararının bir kişi tarafından incelenmesi için desteğe yazabilirsiniz.",
            "Dosyalar cihazda işlenir. Lisans servisine dosya adları, yolları ve içerikleri gönderilmez. Tercihler, dosya yollarını içerebilen işlem geçmişi, kurtarma günlükleri, lisans ve kabul kaydı cihazda kalır. Kabul sürümü, dili ve zamanı yerel olarak saklanır. Bu kayıtlar silinene veya yenilenene kadar kalabilir. Uygulamayı kaldırmak tüm kayıtları silmeyebilir. İşlemler sürerken kurtarma günlüklerini silmeyin.",
            "GitHub indirme, güncelleme sorgusu ve sorun bildirimi sırasında IP adresi ve bağlantı bilgilerini işleyebilir. GitHub Issues herkese açıktır. Dosya yollarını, ekran görüntülerindeki kişisel bilgileri ve kodları çıkarın. Destek için gönderdiğiniz e-posta adresi ve mesajınız Gmail üzerinden talebinizi yanıtlamak için işlenir. Gereksiz kişisel bilgi göndermeyin.",
            "Alıcılar, saklama ve yurt dışı aktarım koşulları. {{TR}}",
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
            "FileWorks 0.10.4 is a free Windows beta. The publisher and data controller is Ömer Yiğit Kartal (Türkiye). Contact fileworks.support@gmail.com for support or privacy requests.",
            "By accepting these terms you receive a personal, non-transferable, non-exclusive licence to evaluate the software on devices and files you are authorised to manage. Rights remain with their owners. Statutory rights and third-party licences remain in effect. Exit if you do not accept. You can uninstall at any time.",
            "Review targets and keep independent backups before copying, moving, overwriting or merging. Power loss, hardware failure or competing writes can cause data loss. Recovery may be incomplete. These warnings do not exclude mandatory consumer remedies or liability that cannot legally be limited.",
            "No account, card or payment is required. You will not be charged when the beta ends. Do not send card details, licence codes or private files to support.",
            "Third-party components retain their own licences. The dependency list includes build tools and platform-specific packages."
        ]],
        ["Privacy notice and Turkish data protection law", [
            "The data controller is Ömer Yiğit Kartal (Türkiye). Contact fileworks.support@gmail.com. After you accept the terms and continue, the app automatically checks beta access. This notice explains how your data is handled. Acknowledging it does not give consent.",
            "During activation and renewal the app automatically sends a product-specific device digest and shared start time over HTTPS. The server sees your IP address. Cloudflare Workers and D1 use separate keyed digests of the IP and request subject with timestamps for rate limiting. Counters use a 15-minute window. Cleanup runs every 15 minutes and may be delayed by outages. Beta checks do not store the device digest in the paid licence table. These intervals do not apply to provider logs.",
            "Access is based on contractual necessity (Turkish Law No. 6698, Article 5(2)(c), and GDPR Article 6(1)(b) where applicable). Protecting availability against excessive requests relies on legitimate interests balanced against your rights (Article 5(2)(f) and GDPR Article 6(1)(f)). Digests are pseudonymous. Contact support for human review of an incorrect access decision.",
            "Files are processed locally. File names, paths and contents are not sent to the licensing service. Preferences, history that may include paths, recovery journals, licence and acceptance records including revision, time and language stay on the device until replaced or deleted. Uninstalling may leave records behind. Keep recovery journals while operations are pending.",
            "GitHub may process IP and connection details during downloads, update checks and issue reporting. GitHub Issues are public. Remove paths, personal information in screenshots and codes. Support uses Gmail to process the address and message you send to answer your request. Avoid unnecessary personal information.",
            "Recipients, retention and international transfers. {{EN}}",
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
