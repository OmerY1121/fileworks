"use strict";

document.addEventListener("DOMContentLoaded", async () => {
    const root = byId("support-controls"), result = byId("support-result");
    const dialog = byId("terms");
    const native = Boolean(window.__TAURI_INTERNALS__);
    const call = (action, input = "") => window.__TAURI__.core.invoke("terms_record", { action, input });
    let info = { version: "0.10.5-4076c846e6b2" };
    let lang = globalThis.fileWorksLocale;
    if (lang !== "tr") lang = "en";
    const t = (tr, en) => lang === "tr" ? tr : en;
    function add(parent, tag, text) {
        const node = document.createElement(tag);
        if (text !== undefined) node.textContent = text;
        parent.append(node);
        return node;
    }
    function button(parent, label, handler) {
        const node = add(parent, "button", label);
        node.type = "button";
        node.onclick = async () => {
            node.disabled = true;
            try { await handler(); }
            catch {
                const message = t("İşlem tamamlanamadı. Lütfen tekrar deneyin.", "Could not complete this action. Please try again.");
                if (dialog.open) dialog.querySelector("#terms-error").textContent = message;
                else result.textContent = message;
            } finally { if (node.isConnected) node.disabled = false; }
        };
        return node;
    }
    function section(parent, label) {
        const details = add(parent, "details");
        add(details, "summary", label);
        return details;
    }
    function language(parent, redraw) {
        const select = add(parent, "select");
        select.setAttribute("aria-label", "Dil / Language");
        for (const [name, id] of [["Türkçe","tr"],["English","en"]]) add(select,"option",name).value = id;
        select.value = lang;
        select.onchange = () => {
            lang = select.value;
            globalThis.setFileWorksLanguage(lang);
            redraw();
        };
    }
    const guide = add(document.body, "dialog");
    guide.id = "fw-guide";
    guide.setAttribute("aria-labelledby", "fw-guide-title");
    const guideButton = byId("open-guide");
    guideButton.onclick = () => showGuide(false);

    const guideSections = {
        home: 0, explorer: 1, "archive-studio": 3, "storage-studio": 4,
        duplicates: 4, compare: 5, "compare-studio": 5, hash: 5,
        fileflow: 6, "delivery-guard": 6, queue: 7, history: 7, recovery: 7, settings: 0
    };
    byId("page-help").onclick = () => showGuide(false, guideSections[activePage]);

    function showGuide(firstUse, start = 0) {
        if (guide.open) return;
        const pages = [
            ["home", t("Başlangıç", "Introduction"), t("FileWorks’e başlarken", "Getting started"),
                t("Dosyalarınızı görmek için Dosyalar’ı açın. Diğer araçları Ana Sayfa’da arayabilirsiniz.",
                  "Open Files to browse a folder. Search for other tools on the home page."),
                t("Bulunduğunuz bölümle ilgili yardım için üstteki ? düğmesine basın.",
                  "Click ? at the top of a page for help with that tool.")],
            ["columns", t("Dosyalar", "Files"), t("İki klasörü yan yana açın", "Open two folders side by side"),
                t("Dosyalar bölümünde “Çift panel”i açın. Her panelde “Klasör seç”e basıp bir klasör açın.",
                  "In Files, turn on Dual pane and choose a folder on each side."),
                t("Birden fazla dosyayı yeniden adlandırmak için dosyaları seçip F2’ye basın. Önizlemede yeni adları kontrol edin.",
                  "To rename several files, select them and press F2. Check the new names in the preview.")],
            ["copy", t("Dosya işlemleri", "File operations"), t("Kopyalama ve taşıma", "Copy and move"),
                t("Bir dosya seçin, Kopyala’ya basın ve hedef klasörü seçin. Dosyanın aslı yerinde kalır.",
                  "Select a file, click Copy and choose a destination. The original stays in place."),
                t("Taşı’yı seçerseniz işlem tamamlandığında dosya yalnızca hedef klasörde kalır.",
                  "If you choose Move, the file is removed from the source folder after the move succeeds.")],
            ["archive", t("Arşivler", "Archives"), t("Arşiv oluşturma ve açma", "Create and open archives"),
                t("Arşiv oluştur ile dosyaları tek bir arşivde toplayın. İçeriğini görmek için Arşiv içeriği’ni açın.",
                  "Use Create archive to pack several files together. Open Archive contents to see what’s inside."),
                t("Dosyaları çıkarmak için arşivi ve boş bir hedef klasör seçin.",
                  "To extract files, select an archive and an empty destination folder.")],
            ["storage", t("Disk araçları", "Disk tools"), t("Diskte ne yer kaplıyor?", "What’s taking up space?"),
                t("Bir klasörü tarayın. Disk haritasında en büyük kutular en çok yer kaplayan dosya ve klasörleri gösterir.",
                  "Scan a folder. The largest blocks on the disk map show the files and folders using the most space."),
                t("Yinelenen dosyaların içeriği aynıdır. Benzer fotoğraflar farklı olabilir. Temizlikten önce saklayacağınız kopyayı kontrol edin.",
                  "Duplicates have the same content. Similar photos can differ. Check which copy you’re keeping before cleanup.")],
            ["compare", t("Karşılaştırma", "Comparison"), t("Dosyaları karşılaştırın", "Compare files"),
                t("İki dosyanın içeriğini Karşılaştır ile kontrol edin. Klasörleri eşitlemek için Karşılaştır ve birleştir’i açın.",
                  "Use Compare to check two files. Open Compare and merge to review folder differences before syncing."),
                t("Bir indirmeyi doğrulamak için Dosya özeti’nde yayıncının verdiği özeti girin ve aynı algoritmayı seçin.",
                  "To verify a download, enter the publisher’s checksum in File checksums and select the same algorithm.")],
            ["flow", t("Otomasyon ve teslim", "Automation and delivery"), t("Kuralları ve paketleri kontrol edin", "Check rules and packages"),
                t("Otomasyon’da iki klasör seçip Yeni dosya bekle’ye basın. İlk klasöre bir dosya ekleyin. Kopyayı onaylamadan önce hedefi kontrol edin.",
                  "In Automation, choose two folders and click Wait for the next file. Add a file to the first folder. Check the destination before approving the copy."),
                t("Teslim paketleri’nde göndereceğiniz dosyaları gözden geçirin veya aldığınız paketi doğrulayın.",
                  "In Delivery packages, review files before sharing them or verify a package you received.")],
            ["recovery", t("Kurtarma", "Recovery"), t("Bir işlem yarım kalırsa", "If an operation stops"),
                t("İşlem sırası’nda bekleyen işleri, Geçmiş’te tamamlanan işlemleri kontrol edin.",
                  "Check the Queue for pending jobs and History for completed operations."),
                t("Kurtarma’da hangi işlemlerin geri alınabildiğini görebilirsiniz. Her işlem geri alınamaz.",
                  "Open Recovery to see which operations you can undo. Some changes are permanent.")]
        ];
        guide.replaceChildren();
        guide.lang = lang;
        const bar = add(guide,"div");
        bar.className = "guide-bar";
        add(bar,"strong",t("Kullanım kılavuzu","User guide")).id = "fw-guide-title";
        button(bar,firstUse ? t("Atla","Skip") : t("Kapat","Close"),() => guide.close());
        const topics = add(guide, "label", t("Konu", "Topic"));
        topics.className = "guide-topics";
        const select = add(topics, "select");
        select.setAttribute("aria-label", t("Konu", "Topic"));
        for (const [, topic] of pages) add(select, "option", topic);
        select.onchange = () => move(select.selectedIndex - index);
        const body = add(guide,"div");
        body.className = "guide-page";
        body.setAttribute("aria-live","polite");
        body.setAttribute("aria-atomic","true");
        const controls = add(guide,"div");
        controls.className = "guide-controls";
        let index = start;
        const back = add(controls,"button","← " + t("Geri","Back"));
        back.type = "button";
        back.onclick = () => move(-1);
        const count = add(controls,"span");
        const next = button(controls,"",() => {
            if (index === pages.length - 1) guide.close();
            else move(1);
        });
        function move(step) {
            index = Math.max(0, Math.min(pages.length - 1, index + step));
            const [symbol, , title, description, tip] = pages[index];
            body.replaceChildren();
            select.selectedIndex = index;
            const heading = add(body, "h2");
            const glyph = add(heading, "span");
            glyph.setAttribute("aria-hidden", "true");
            glyph.innerHTML = icon(symbol);
            heading.append(title);
            add(body,"p",description);
            add(body,"p",tip).className = "guide-tip";
            body.scrollTop = 0;
            count.textContent = (index + 1) + " / " + pages.length;
            back.disabled = index === 0;
            next.textContent = index === pages.length - 1 ? t("Bitir","Done") : t("İleri","Next") + " →";
            if (!index && step < 0 && document.activeElement !== select) next.focus();
        }
        guide.onkeydown = event => {
            if (event.target === select) return;
            if (event.altKey || event.ctrlKey || event.metaKey) return;
            if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
            event.preventDefault();
            event.stopPropagation();
            move(event.key === "ArrowRight" ? 1 : -1);
        };
        move(0);
        guide.showModal();
        next.focus();
    }

    let offerStartupCheck = false;
    function legal(required) {
        dialog.replaceChildren();
        dialog.lang = lang;
        if (lang !== globalThis.fileWorksLocale) add(dialog,"p",t("Ana arayüz bir sonraki açılışta Türkçe olacak.","The workspace will use English on next launch."));
        language(dialog, () => legal(required));
        add(dialog,"h2",required ? t("FileWorks’e hoş geldiniz","Welcome to FileWorks") : t("Koşullar ve gizlilik","Terms and privacy")).id = "terms-title";
        add(dialog,"small",info.version);
        if (required) add(dialog,"p",t(
            "Dosyalarınız bilgisayarınızda işlenir. Tüm araçları çevrimdışı kullanabilirsiniz.",
            "Your files are processed on this computer. You can use the file tools offline."));
        const docs = add(dialog,"div");
        docs.className = "documents";
        fileWorksLegal[lang].forEach(([title, paragraphs], index) => {
            const group = section(docs, title);
            group.open = false;
            for (const paragraph of paragraphs) add(group,"p",paragraph);
            if (index === 0 && native) button(group,t("Bağımlılıkları göster","Show dependencies"),async () => {
                const text = await call("notices");
                (group.querySelector("pre") || add(group,"pre")).textContent = text;
            });
        });
        add(dialog,"p").id = "terms-error";
        if (required) {
            const label = add(dialog,"label");
            const agree = add(label,"input");
            agree.type = "checkbox";
            agree.id = "terms-agreement";
            label.append(t(" Kullanım koşullarını okudum, kabul ediyorum.",
                " I have read and accept the terms of use."));
            const noticeLabel = add(dialog,"label");
            const read = add(noticeLabel,"input");
            read.type = "checkbox";
            read.id = "privacy-read";
            noticeLabel.append(t(" KVKK ve gizlilik bildirimini okudum.",
                " I have read the privacy notice."));
            add(dialog,"small",t("Bu bildirim için açık rıza istenmiyor.",
                "Acknowledging the notice does not give consent."));
            if (offerStartupCheck) {
                const label = add(dialog, "label");
                const updates = add(label, "input");
                const setting = byId("update-auto");
                updates.type = "checkbox";
                updates.id = "welcome-update-auto";
                updates.checked = setting.checked;
                label.append(t(" Açılışta GitHub’da güncelleme ara (isteğe bağlı).",
                    " Check GitHub for updates at startup (optional)."));
                updates.onchange = () => {
                    setting.checked = updates.checked;
                    setting.dispatchEvent(new Event("change"));
                };
            }
            add(dialog,"br");
            button(dialog,t("Çıkış","Exit"),() => call("decline"));
            const accept = button(dialog,t("Kabul et ve devam et","Accept and continue"),async () => {
                if (!agree.checked || !read.checked) return;
                info.record = await call("accept",lang);
                dialog.close();
                document.dispatchEvent(new Event("fileworks:terms-ready"));
                render();
                try {
                    if (localStorage.getItem("fileworks.guide.seen") === "1") return;
                    localStorage.setItem("fileworks.guide.seen","1");
                } catch { /* The acceptance record still prevents repeat prompts at startup. */ }
                showGuide(true);
            });
            accept.disabled = true;
            agree.onchange = read.onchange = () => { accept.disabled = !agree.checked || !read.checked; };
        } else button(dialog,t("Kapat","Close"),() => { dialog.close(); render(); });
        if (!dialog.open) dialog.showModal();
    }
    dialog.oncancel = event => { if (native && !info.record) event.preventDefault(); };

    function render() {
        guideButton.lang = lang;
        guideButton.textContent = t("Kullanım kılavuzu","User guide");
        root.replaceChildren();
        root.lang = lang;
        result.textContent = "";
        button(root,t("Koşullar ve gizlilik","Terms and privacy"),() => legal(false));
        const support = add(root,"p",t("Destek ve öneriler · ","Support and suggestions · "));
        const email = add(support,"strong","fileworks.support@gmail.com");
        email.id = "fw-support-email";
        add(root,"small",t("İlk mesajda uygulama sürümünü ve sorunu yazmanız yeterli. Dosya veya günlük eklemeyin.",
            "Start with the app version and a description of the problem. Leave out files and logs."));
        add(root,"br");
        button(support,t("E-postayı kopyala","Copy email address"),async () => {
            await navigator.clipboard.writeText(email.textContent);
            result.textContent = t("E-posta adresi kopyalandı.","Email address copied.");
        });
        if (info.record) add(root,"p",t("Kabul kaydı · ","Accepted · ") + info.version + " · " +
            new Date(info.record.time*1000).toLocaleDateString(lang) + " · " + info.record.locale);
        add(root,"p",t("GitHub’da öneriler ve hata bildirimleri herkese açıktır. Dosya yollarını ve kişisel bilgileri silin. Güvenlik sorunlarını e-postayla bildirin.",
            "GitHub issues are public. Remove paths and personal details. Report security issues by email."));
        const feedback = add(root,"output","https://github.com/OmerY1121/fileworks-releases/issues/new/choose");
        button(root,t("Bağlantıyı kopyala","Copy feedback link"),async () => {
            await navigator.clipboard.writeText(feedback.textContent);
            result.textContent = t("Bağlantı kopyalandı.","Link copied.");
        });
    }
    byId("app-language").onchange = event => {
        lang = event.target.value;
        globalThis.setFileWorksLanguage(lang);
        render();
    };
    if (native) {
        dialog.showModal();
        try {
            info = await call("info");
            if (!info.record) {
                offerStartupCheck = await signedUpdatesAvailable;
                legal(true);
            } else {
                dialog.close();
                document.dispatchEvent(new Event("fileworks:terms-ready"));
            }
        } catch {
            dialog.textContent = t("Koşullar okunamadı. Uygulamayı yeniden başlatın.","Unable to read terms. Restart FileWorks.");
            return;
        }
    }
    render();
});
