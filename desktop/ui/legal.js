"use strict";

// Evaluation draft. Review the terms before distribution.
const fileWorksLegal = {
    tr: [
        ["Kullanım koşulları ve son kullanıcı lisansı", [
            "FileWorks 0.10.4 ücretsiz Windows beta sürümüdür. Yayıncı ve veri sorumlusu {{NAME}}. Yazışma adresi {{ADDRESS}}. Destek ve gizlilik başvuruları için fileworks.support@gmail.com adresini kullanın.",
            "Koşulları kabul ettiğinizde, yetkili olduğunuz cihazlarda ve dosyalarda yazılımı denemek için size kişisel, devredilemez ve münhasır olmayan kullanım hakkı verilir. Yazılım üzerindeki haklar sahiplerinde kalır. Kanuni haklarınız ve üçüncü taraf lisansları saklıdır. Koşulları kabul etmiyorsanız çıkın. Dilediğiniz zaman uygulamayı kaldırabilirsiniz.",
            "Kopyalama, taşıma, üzerine yazma veya birleştirme öncesinde hedefleri kontrol edin ve bağımsız yedek alın. Güç kesintisi, donanım arızası ve başka programların müdahalesi veri kaybına neden olabilir. Kurtarma her durumda mümkün olmayabilir. Bu uyarılar kanuni tüketici haklarını ve sınırlandırılamayan sorumlulukları ortadan kaldırmaz."
        ]],
        ["Ücretsiz beta", [
            "Ortak beta süresi 60 gündür. İlk doğrulama için internet gerekir. İmzalı erişim en fazla 14 gün çevrimdışı geçerlidir ve beta bitişini aşamaz. Süre dolunca aynı kurulum Free veya geçerli lisansınızla devam eder.",
            "Beta derlemesinde paket özellikleri ödeme ve hesap gerektirmeden denenebilir. Beta özellikleri değişebilir. Deneme erişimi gelecekte ücretli lisans hakkı sağlamaz. Tek kopyası olan veya kritik dosyalarla deneme yapmayın. Sorun bildiriminde dosya içeriklerini, aktivasyon kodlarını ve kişisel bilgileri paylaşmayın.",
            "Geç katılım ve yeniden kurulum süreyi uzatmaz. Doğrulama yenilenemezse çevrimdışı süre sonunda beta hakları durur. Free ve kurtarma kullanılabilir. Erişim sona erdiği için dosyalarınız silinmez. Güvenlik kontrolleri bazı Windows işlemlerini sınırlayabilir."
        ]],
        ["İade, iptal ve destek", [
            "Bu sürümde satış, kart tahsilatı, abonelik veya otomatik ücretli geçiş yoktur. Ödeme yapmanız istenirse işlem yapmadan destek adresine bildirin. Kart bilgisi, lisans kodu veya özel dosya göndermeyin. Gelecekteki satışlar ayrı koşullara tabi olacaktır. Bu kabul cayma veya diğer yasal haklardan feragat anlamına gelmez."
        ]],
        ["KVKK aydınlatması ve gizlilik", [
            "Yukarıda belirtilen yayıncı, beta hizmetini sunmak ve destek sağlamak için aşağıdaki bilgileri işler. Bu bildirim açık rıza talebi değildir. Beta etkinleştirmesi isteğe bağlıdır. Doğrulama olmadan beta ayrıcalıkları kullanılamaz.",
            "Beta erişimi için ürüne özgü cihaz özeti ve ortak başlangıç zamanı HTTPS ile gönderilir. Sunucu IP adresinizi görür. Cloudflare Workers ve D1, istek sayısını sınırlamak için IP ve istek konusu için ayrı anahtarlı özetler ve zaman damgası tutar. Sayaçlar 15 dakikalık pencere kullanır. Temizlik 15 dakikada bir çalışır ve kesintide gecikebilir. Beta doğrulaması cihaz özetini ücretli lisans tablosuna yazmaz. Bu süreler altyapı sağlayıcısının günlükleri için geçerli değildir.",
            "Uygulama bu verileri doğrulama ve yenileme sırasında otomatik toplar. Erişim sağlamak için sözleşmenin ifasına (KVKK m.5/2-c, uygulanıyorsa GDPR m.6/1-b), hizmeti aşırı isteklerden korumak için temel haklarınızı gözeterek meşru menfaate (KVKK m.5/2-f, GDPR m.6/1-f) dayanılır. Özetler takma adlı verilerdir. Hatalı erişim kararının bir kişi tarafından incelenmesi için desteğe yazabilirsiniz.",
            "Dosyalar yerel olarak işlenir. Lisans servisine dosya adları veya içerikleri gönderilmez. Tercihler, işlem geçmişi, lisans ve kabul kaydı cihazda tutulur. Onay sürümü, dili ve zamanı yerel olarak kaydedilir. Dosya kurtarma günlüklerini devam eden işlemler varken silmeyin. Bu yerel kayıtlar silinene veya uygulama tarafından yenilenene kadar kalabilir. Uygulamayı kaldırmak tüm kayıtları silmeyebilir.",
            "GitHub indirme, güncelleme sorgusu ve sorun bildirimi sırasında IP adresi ve bağlantı bilgilerini işleyebilir. GitHub Issues herkese açıktır. Dosya yollarını, ekran görüntülerindeki kişisel bilgileri ve kodları çıkarın. Destek için gönderdiğiniz e-posta adresi ve mesajınız Gmail üzerinden talebinizi yanıtlamak için işlenir. Gereksiz kişisel bilgi göndermeyin.",
            "Alıcılar, saklama ve yurt dışı aktarım koşulları. {{TR}}",
            "KVKK m.11 kapsamında işleme durumunu, amaç ve amaca uygun kullanımı, yurt içi ve dışındaki alıcıları öğrenme, bilgi, düzeltme, şartları varsa silme veya yok etme, işlemlerin alıcılara bildirilmesini isteme, yalnızca otomatik analizle aleyhinize oluşan sonuca itiraz ve hukuka aykırı işlemeden doğan zararın giderilmesini talep haklarınız vardır. Yukarıdaki iletişim kanallarından başvuru usulünü öğrenebilirsiniz. Usulüne uygun KVKK başvuruları en geç 30 gün içinde yanıtlanır. Kurula şikâyet hakkınız saklıdır.",
            "GDPR uygulanıyorsa koşulları kapsamında erişim, düzeltme, silme, kısıtlama, taşınabilirlik, meşru menfaate dayalı işlemeye itiraz ve yetkili denetim makamına şikâyet haklarınız vardır."
        ]],
        ["Üçüncü taraf bileşenleri", [
            "Rust, Tauri ve diğer bağımlılıkların kendi lisansları geçerlidir. Sistem bileşenleri arasında Windows WebView2 ve curl bulunabilir. Aşağıdaki bağımlılık dökümü derleme ve platforma özgü paketleri de içerir. Tam telif ve lisans bildirimleri yayımlanacak paket için ayrıca doğrulanmalıdır."
        ]]
    ],
    en: [
        ["Terms of use and end-user licence", [
            "FileWorks 0.10.4 is a free Windows beta. The publisher and data controller is {{NAME}}. Postal address is {{ADDRESS}}. Contact fileworks.support@gmail.com for support or privacy requests.",
            "By accepting these terms you receive a personal, non-transferable, non-exclusive licence to evaluate the software on devices and files you are authorised to manage. Rights remain with their owners. Statutory rights and third-party licences remain in effect. Exit if you do not accept. You can uninstall at any time.",
            "Review targets and keep independent backups before copying, moving, overwriting or merging. Power loss, hardware failure or competing writes can cause data loss. Recovery may be incomplete. These warnings do not exclude mandatory consumer remedies or liability that cannot legally be limited."
        ]],
        ["Free beta", [
            "The shared beta lasts 60 days. Initial verification requires internet. Signed offline access lasts up to 14 days and ends with the beta at the latest. The same installation then continues on Free or your valid paid plan.",
            "The beta build offers evaluation access to plan features without payment or an account. Features may change. Testing does not grant a future paid licence. Use disposable copies and keep critical files separate. Remove file contents, codes and personal information from bug reports.",
            "Joining late or reinstalling does not extend the deadline. If renewal fails, beta access stops when offline access expires. Free and recovery remain available. Expiry does not delete your files. Safety checks may restrict some Windows operations."
        ]],
        ["Refunds, cancellation and support", [
            "There are no sales, card charges, subscriptions or automatic paid conversions in this beta. Report requests for payment to support before taking action. Do not send payment details, licence codes or private files. Future sales will have separate terms. Acceptance does not waive withdrawal or other statutory rights."
        ]],
        ["Privacy notice and international transfers", [
            "The publisher identified above processes the information below to provide beta access and support. This notice does not request consent. Activation is optional. Beta privileges require verification.",
            "During activation and renewal the app automatically sends a product-specific device digest and shared start time over HTTPS. The server sees your IP address. Cloudflare Workers and D1 use separate keyed digests of the IP and request subject with timestamps for rate limiting. Counters use a 15-minute window. Cleanup runs every 15 minutes and may be delayed by outages. Beta checks do not store the device digest in the paid licence table. These intervals do not apply to provider logs.",
            "Access is based on contractual necessity (Turkish Law No. 6698, Article 5(2)(c), and GDPR Article 6(1)(b) where applicable). Protecting availability against excessive requests relies on legitimate interests balanced against your rights (Article 5(2)(f) and GDPR Article 6(1)(f)). Digests are pseudonymous. Contact support for human review of an incorrect access decision.",
            "Files are processed locally. File names and contents are not sent to the licensing service. Preferences, history, licence and acceptance records including revision, time and language stay on the device until replaced or deleted. Uninstalling may leave records behind. Keep recovery journals while operations are pending.",
            "GitHub may process IP and connection details during downloads, update checks and issue reporting. GitHub Issues are public. Remove paths, personal information in screenshots and codes. Support uses Gmail to process the address and message you send to answer your request. Avoid unnecessary personal information.",
            "Recipients, retention and international transfers. {{EN}}",
            "Under Article 11 of Turkish Law No. 6698 you may ask whether and how data is processed, its purposes and use, and domestic and foreign recipients. You may request information, correction, deletion or destruction where applicable, notification of recipients, object to adverse results based solely on automated analysis and seek compensation for unlawful processing. Contact us above for application procedures. Valid applications under Turkish law receive a response within 30 days. You may complain to the Board under applicable procedures.",
            "Where the GDPR applies, you may have rights of access, correction, erasure, restriction, portability, objection to processing based on legitimate interests and complaint to a supervisory authority."
        ]],
        ["Third-party software", [
            "Rust, Tauri and other dependencies retain their own terms. System components can include Windows WebView2 and curl. The inventory includes build and platform-specific dependencies. Full copyright and licence notices must be checked against the shipping package."
        ]]
    ]
};
