"use strict";

// Bump TERMS in membership.rs when the agreement changes.
const fileWorksLegal = {
    tr: [
        ["Kullanım koşulları ve son kullanıcı lisansı", [
            "FileWorks 0.10.4 geliştirme sürümüdür. Bu metin deneme kullanımına ilişkin taslaktır. Ticari satış henüz açık değildir. Destek ve gizlilik başvuruları için fileworks.support@gmail.com adresine yazabilirsiniz.",
            "FileWorks’ü yönetme yetkiniz olan dosyalarda, size sunulan paket ve cihaz sınırları içinde kullanabilirsiniz. Yazılımın mülkiyeti devredilmez. Aktivasyon kodunu başkalarına dağıtmayın. Kanunun tanıdığı haklar ve üçüncü taraf lisansları saklıdır.",
            "Kopyalama, taşıma, üzerine yazma veya birleştirme öncesinde hedefleri kontrol edin ve bağımsız yedek alın. Güç kesintisi, donanım arızası ve başka programların müdahalesi veri kaybına neden olabilir. Kurtarma her durumda mümkün olmayabilir. Bu uyarılar kanuni tüketici haklarını ve sınırlandırılamayan sorumlulukları ortadan kaldırmaz."
        ]],
        ["Ücretsiz beta", [
            "Ortak beta süresi 60 gündür. İlk doğrulama için internet gerekir. İmzalı erişim en fazla 14 gün çevrimdışı geçerlidir ve beta bitişini aşamaz. Süre dolunca aynı kurulum Free veya geçerli lisansınızla devam eder.",
            "Beta derlemesinde paket özellikleri ödeme ve hesap gerektirmeden denenebilir. Beta özellikleri değişebilir. Deneme erişimi gelecekte ücretli lisans hakkı sağlamaz. Tek kopyası olan veya kritik dosyalarla deneme yapmayın. Sorun bildiriminde dosya içeriklerini, aktivasyon kodlarını ve kişisel bilgileri paylaşmayın."
        ]],
        ["İade, iptal ve destek", [
            "Sandbox işlemleri deneme amaçlıdır. Gerçek ödeme alınmaz. Satış açıldığında ödeme ekranındaki satıcı, nihai fiyat, vergi, teslimat ve cayma koşullarını satın almadan önce inceleyin. Tek seferlik lisans için yinelenen abonelik ödemesi planlanmıyor.",
            "İade veya ayıplı ürün başvurusu için satış belgesindeki kanala ya da destek adresine işlem numarasıyla başvurun. Kart bilgisi veya lisans kodu göndermeyin. Zorunlu haklarınız saklıdır. Bu onay dijital içerik için cayma hakkından feragat anlamına gelmez.",
            "Başvuru tek başına lisansı kapatmaz. Tam iade veya onaylı tam ters ibraz sonrası ücretli haklar bir sonraki başarılı kontrolde kalkar. Yalnız yükseltme iade edilirse Personal sınırlarına dönülür. Kısmi iadeler ve itirazlar incelenir. Kullanıcı dosyaları bu nedenle silinmez. Hatalı kısıtlamalara destek üzerinden itiraz edebilirsiniz."
        ]],
        ["KVKK aydınlatması ve gizlilik", [
            "Bu bildirim taslaktır. GitHub geri bildirimi herkese açıktır. Özel verileri paylaşmayın. Yayıncı ve veri sorumlusunun yasal kimliği, adresi, kesin saklama süreleri ve uluslararası aktarım düzeni doğrulanmadan genel dağıtım ve gerçek satış açılmamalıdır. İletişim adresi fileworks.support@gmail.com.",
            "Beta erişimi için ürüne özgü cihaz özeti ve ortak başlangıç zamanı HTTPS ile gönderilir. Sunucu IP adresinizi görür. Cloudflare Workers ve D1, istek sayısını sınırlamak için IP ve istek konusu için ayrı anahtarlı özetler ve zaman damgası tutar. Sayaçlar 15 dakikalık pencere kullanır. Temizlik 15 dakikada bir çalışır ve kesintide gecikebilir. Beta doğrulaması cihaz özetini ücretli lisans tablosuna yazmaz. Bu süreler altyapı sağlayıcısının günlükleri için geçerli değildir.",
            "Dosyalar yerel olarak işlenir. Lisans servisine dosya adları veya içerikleri gönderilmez. Tercihler, işlem geçmişi, lisans ve kabul kaydı cihazda tutulur. Onay sürümü, dili ve zamanı yerel olarak kaydedilir. Dosya kurtarma günlüklerini devam eden işlemler varken silmeyin.",
            "Etkinleştirmede cihaz kimliğinin ürüne özgü özeti ve kod, ücretli lisans denetiminde imzalı lisans belgesi HTTPS üzerinden iletilir. Bağlantı varsa açılış ve kullanım sırasında son başarılı denetimden yaklaşık 24 saat sonra yeniden kontrol edilir. Ücretli özellikler son imzalı doğrulamadan itibaren en fazla 30 gün çevrimdışı çalışır. Süre dolduğunda Free ve kurtarma kullanılabilir. Bu takma adlı bilgiler anonim değildir. Güncelleme sorgusu etkinleştirilirse GitHub IP adresinizi ve bağlantı bilgilerini görebilir.",
            "Ödeme ve kurtarma sırasında Paddle işlem ve müşteri kimlikleri, e-posta adresi, lisans hakları ve cihaz kayıtları işlenebilir. Amaçlar sözleşmenin kurulması ve yürütülmesi, yasal yükümlülükler ve orantılı kötüye kullanım denetimidir. Olası dayanaklar KVKK m.5/2 ve uygulanırsa GDPR m.6 kapsamındaki sözleşme, yasal yükümlülük ve meşru menfaattir. Gerekli denge ve aktarım değerlendirmesi satış öncesi tamamlanmalıdır.",
            "Barındırma, ödeme ve e-posta sağlayıcıları yurt dışında olabilir. KVKK m.9 ve ilgili GDPR aktarım güvenceleri doğrulanmayı bekliyor. Bu bildirim aktarım için açık rıza talebi değildir. İstek sınırları için anahtarlı özetler ve doğrulama kodları 15 dakika, cihaz taşıma kayıtları 90 gün süreyle kullanılır. Süresi geçen kayıtlar temizleme sırasında silinir. Sipariş ve lisans kayıtları için yasal süreler henüz kesinleşmemiştir.",
            "KVKK m.11 kapsamında işleme, amaç ve alıcılar hakkında bilgi, düzeltme, şartları varsa silme veya yok etme, alıcılara bildirme, otomatik sonuca itiraz ve zarar giderimi talep edebilirsiniz. GDPR uygulanıyorsa ayrıca kısıtlama, taşınabilirlik, itiraz, rızayı geri çekme ve yetkili makama şikâyet hakları geçerli olabilir. Başvuru için destek adresine yazın."
        ]],
        ["Üçüncü taraf bileşenleri", [
            "Rust, Tauri ve diğer bağımlılıkların kendi lisansları geçerlidir. Sistem bileşenleri arasında Windows WebView2 ve curl bulunabilir. Aşağıdaki bağımlılık dökümü derleme ve platforma özgü paketleri de içerir. Tam telif ve lisans bildirimleri yayımlanacak paket için ayrıca doğrulanmalıdır."
        ]]
    ],
    en: [
        ["Terms of use and end-user licence", [
            "FileWorks 0.10.4 is a development build. These draft terms cover evaluation. Commercial sales are closed. Contact fileworks.support@gmail.com for support or privacy requests.",
            "You may use FileWorks on files you are authorised to manage within the plan and device limits provided to you. Ownership of the software stays with its rights holders. Do not share activation codes. Statutory rights and third-party licences remain in effect.",
            "Review targets and keep independent backups before copying, moving, overwriting or merging. Power loss, hardware failure or competing writes can cause data loss. Recovery may be incomplete. These warnings do not exclude mandatory consumer remedies or liability that cannot legally be limited."
        ]],
        ["Free beta", [
            "The shared beta lasts 60 days. Initial verification requires internet. Signed offline access lasts up to 14 days and ends with the beta at the latest. The same installation then continues on Free or your valid paid plan.",
            "The beta build offers evaluation access to plan features without payment or an account. Features may change. Testing does not grant a future paid licence. Use disposable copies and keep critical files separate. Remove file contents, codes and personal information from bug reports."
        ]],
        ["Refunds, cancellation and support", [
            "Sandbox transactions use test payments only. Before any future sale, review the seller, final price, taxes, supply and withdrawal terms at checkout. The proposed licence is a one-time purchase without subscription charges.",
            "For a refund or defect, contact the seller listed on the receipt or email support with the transaction ID. Never send card details or licence codes. Mandatory rights remain in effect. Accepting these terms does not waive digital-content withdrawal rights.",
            "A request alone does not disable a licence. An approved full refund or full chargeback removes paid access on the next successful check. A refunded upgrade restores Personal limits. Partial refunds and disputes require review. Your files are preserved. Contact support to challenge an incorrect restriction."
        ]],
        ["Privacy notice and international transfers", [
            "Draft notice. GitHub feedback is public. Remove private data before posting. The publisher and controller's identity, address, final retention periods and international transfer arrangements must be confirmed before public distribution or sales. Contact fileworks.support@gmail.com.",
            "Beta checks send the campaign start and a product-specific device digest over HTTPS. Cloudflare Workers sees the IP address. D1 stores separate keyed digests for the address and request subject with timestamps for rate limiting. The rolling window is 15 minutes. Cleanup runs every 15 minutes and may be delayed by outages. Beta checks do not register paid seats. These intervals do not govern provider logs.",
            "Files are processed locally. File names and contents stay out of the licensing service. Preferences, operation history, licences and the terms record including version, language and time are stored locally. Preserve recovery journals while operations are pending.",
            "Activation sends a product-specific device hash and code over HTTPS. Paid checks send the signed licence when connected at startup or during use, normally after 24 hours since the last successful check. Paid access works offline for up to 30 days from the last signed verification. Free and recovery remain available afterwards. These pseudonymous identifiers are personal data. Optional update checks expose IP and connection details to GitHub.",
            "Paddle transaction and customer IDs, email, device records and entitlements may be processed for fulfilment, recovery, legal obligations and proportionate fraud prevention. Proposed bases under GDPR Article 6 and Turkish Law 6698 Article 5 include contract, legal obligation and legitimate interests subject to assessment.",
            "Hosting, payment and email providers may operate abroad. Applicable GDPR transfer safeguards and Turkish Article 9 requirements still need confirmation. This notice does not request consent for transfers. Keyed rate counters and verification codes have 15-minute windows. Device transfer limits use the last 90 days of transfer timestamps. Expired records are removed during cleanup. Statutory retention periods for orders and licences are pending.",
            "Contact support about access, purposes, recipients, correction, deletion, recipient notification, objections to automated outcomes and remedies for damage under Turkish Article 11. Depending on your jurisdiction, you may also request restriction or portability, object to processing, withdraw consent where used or complain to a supervisory authority."
        ]],
        ["Third-party software", [
            "Rust, Tauri and other dependencies retain their own terms. System components can include Windows WebView2 and curl. The inventory includes build and platform-specific dependencies. Full copyright and licence notices must be checked against the shipping package."
        ]]
    ]
};
