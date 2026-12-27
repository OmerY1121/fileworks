"use strict";

document.addEventListener("DOMContentLoaded", async () => {
    const root = byId("license-controls"), result = byId("license-result");
    const dialog = byId("terms"), link = byId("plan-link");
    const native = Boolean(window.__TAURI_INTERNALS__);
    const call = (action, input = "", retire = null) =>
        window.__TAURI__.core.invoke("license_portal", { action, input, retire });
    let info = { version: "0.10.4-draft.8", plan: "Free" }, timer;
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
            catch (error) {
                const message = String(error) === "limit"
                    ? t("İstek sınırı doldu. 15 dakika sonra tekrar deneyin.", "Too many requests. Try again in 15 minutes.")
                    : t("İşlem tamamlanamadı. Bilgileri ve bağlantıyı kontrol edin.", "Request failed. Check your details and connection.");
                if (dialog.open) dialog.querySelector("#terms-error").textContent = message;
                else result.textContent = message;
            } finally { if (node.isConnected) node.disabled = false; }
        };
        return node;
    }
    function field(parent, label, secret = true) {
        const input = add(add(parent, "label", label + " "), "input");
        input.type = secret ? "password" : "text";
        input.autocomplete = "off";
        input.spellcheck = false;
        input.maxLength = 80;
        return input;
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
    // Keep the guide separate from acceptance and licence requests.
    const guide = add(document.body, "dialog");
    guide.id = "fw-guide";
    guide.setAttribute("aria-labelledby", "fw-guide-title");
    const guideButton = byId("open-guide");
    guideButton.onclick = () => showGuide(false);

    function showGuide(firstUse) {
        if (guide.open) return;
        const pages = [
            ["home", t("FileWorks’ü neden yaptık?", "Why we built FileWorks"),
                t("Dosyalarınızı düzenlerken neyin değişeceğini önceden görmenizi ve işiniz bittiğinde sonucu kolayca kontrol etmenizi istiyoruz.",
                  "We built FileWorks to help you see what will change before you organise your files and check the result afterwards."),
                t("Örneğin, fotoğraflarınızı harici diske yedeklerken iki klasörü karşılaştırın. Eksik fotoğrafları kopyalayın, sonra tekrar karşılaştırıp gözden kaçan bir şey var mı bakın.",
                  "Backing up photos to an external drive? Compare the two folders, copy the missing photos, then compare again to see if you missed anything.")],
            ["columns", t("İki klasörü yan yana açın", "Open two folders side by side"),
                t("Dosyalar’da Çift panel’e basın. Solda fotoğraflarınızı, sağda yedek klasörünüzü açın. Her iki tarafta da Klasör seç’i kullanabilirsiniz.",
                  "In Files, turn on Dual pane. Open your photos on the left and your backup folder on the right. Use the folder picker on either side."),
                t("Üst klasöre dönmek için adres satırının altındaki klasör adına tıklayın.",
                  "Click a folder name below the address bar to go back up.")],
            ["copy", t("Önce bir dosya kopyalayın", "Copy one file first"),
                t("Soldan bir fotoğraf seçin. Kopyala’ya basın, hedef klasörü seçin ve işlem ekranında yolu kontrol edip onaylayın.",
                  "Select a photo on the left. Click Copy, pick the destination folder, then check the path and confirm."),
                t("Kopyala, fotoğrafın aslını yerinde bırakır. Taşı, fotoğrafı yeni konuma götürür.",
                  "Copy leaves the original in place. Move puts it in the new location.")],
            ["archive", t("Birden çok dosyayı tek ZIP’te toplayın", "Put several files in one ZIP"),
                t("Dosyalar’da Ctrl tuşunu basılı tutarak dosyaları seçin. ZIP’e basın ve arşivin kaydedileceği yeri seçin.",
                  "In Files, hold Ctrl while selecting files. Click ZIP and choose where to save the archive."),
                t("Bir ZIP’i açmak için dosyayı seçin ve Çıkart’a basın. İçindekileri boş bir klasöre çıkartın.",
                  "To unpack a ZIP, select it and click Extract. Choose an empty folder for its contents.")],
            ["storage", t("Diskte ne yer kaplıyor?", "What’s taking up space?"),
                t("Depolama’da incelemek istediğiniz klasörü tarayın. Büyük dosyalara göz atın. Aynı dosyanın başka bir kopyasını arıyorsanız Yinelenenler’i açın.",
                  "Scan a folder in Storage to find large files. Open Duplicates to look for other copies of the same file."),
                t("Bir kopyayı silmeden önce hangi klasörde olduğunu kontrol edin. Yedeğiniz olabilir.",
                  "Check the folder before removing a copy. It might be your backup.")],
            ["compare", t("İki sürüm arasındaki farkı bulun", "Find changes between versions"),
                t("Karşılaştır’da bir belgenin eski ve yeni hâlini seçin. İki klasörün tamamını incelemek için Karşılaştır ve birleştir’i açın.",
                  "In Compare, select the old and new versions of a document. For two entire folders, open Compare & Merge."),
                t("İndirdiğiniz dosyanın sağlamlığını kontrol etmek için Dosya doğrula’da yayıncının verdiği özeti kullanın.",
                  "To check a download, use the publisher’s checksum in Verify file.")],
            ["flow", t("Tekrarlanan işleri kaydedin", "Save a routine"),
                t("Her hafta aynı tür dosyaları ayırıyorsanız FileFlow’da bir kural oluşturun. Önizlemede hangi dosyaların seçildiğine bakın.",
                  "If you sort the same types of files every week, set up a rule in FileFlow. Preview it to see which files match."),
                t("Bir klasörü paylaşmadan önce DeliveryGuard’da paket içeriğini ve uyarıları inceleyin.",
                  "Before sharing a folder, review the package contents and warnings in DeliveryGuard.")],
            ["recovery", t("Bir işlem yarım kalırsa", "If an operation stops"),
                t("İşlem Kuyruğu’nda bekleyen adımı kontrol edin. Geçmiş’te önceki işlemleri görebilirsiniz. Geri alma seçenekleri için Kurtarma’da İşlemlere göz at’a basın.",
                  "Check the Queue for a pending step. History lists earlier operations. In Recovery, browse operations to see available undo options."),
                t("Her işlem geri alınamaz. Bu kılavuzu Ayarlar’dan tekrar açabilirsiniz.",
                  "Some actions can’t be undone. You can reopen this guide in Settings.")]
        ];
        guide.replaceChildren();
        guide.lang = lang;
        const bar = add(guide,"div");
        bar.className = "guide-bar";
        add(bar,"strong",t("Kullanım kılavuzu","User guide")).id = "fw-guide-title";
        button(bar,firstUse ? t("Atla","Skip") : t("Kapat","Close"),() => guide.close());
        const body = add(guide,"div");
        body.className = "guide-page";
        body.setAttribute("aria-live","polite");
        body.setAttribute("aria-atomic","true");
        const controls = add(guide,"div");
        controls.className = "guide-controls";
        let index = 0;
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
            const [symbol,title,description,tip] = pages[index];
            body.replaceChildren();
            // Only built-in artwork, never file or user data.
            add(body,"span").innerHTML = icon(symbol);
            add(body,"h2",title);
            add(body,"p",description);
            add(body,"p",tip).className = "guide-tip";
            body.scrollTop = 0;
            count.textContent = (index + 1) + " / " + pages.length;
            back.disabled = index === 0;
            next.textContent = index === pages.length - 1 ? t("Bitir","Done") : t("İleri","Next") + " →";
            if (!index && step < 0) next.focus();
        }
        guide.onkeydown = event => {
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

    function legal(required) {
        dialog.replaceChildren();
        dialog.lang = lang;
        if (lang !== globalThis.fileWorksLocale) add(dialog,"p",t("Ana arayüz bir sonraki açılışta Türkçe olacak.","The workspace will use English on next launch."));
        language(dialog, () => legal(required));
        add(dialog,"h2",required ? t("FileWorks’e hoş geldiniz","Welcome to FileWorks") : t("Koşullar ve gizlilik","Terms and privacy")).id = "terms-title";
        add(dialog,"small",info.version + (info.version.includes("draft") ? " · " + t("Taslak", "Draft") : ""));
        if (required) add(dialog,"p",t(
            "Dosyalarınız cihazınızda işlenir. Ortak 60 günlük beta için Cloudflare üzerinden lisans kontrolü yapılır. Cihaz özeti ve bağlantı bilgileri ülkeniz dışında işlenebilir.",
            "Files are processed on your device. The shared 60-day beta uses Cloudflare for licence checks. Your device digest and connection data may be processed outside your country."));
        const docs = add(dialog,"div");
        docs.className = "documents";
        fileWorksLegal[lang].forEach(([title, paragraphs], index) => {
            const group = section(docs, title);
            group.open = false;
            for (const paragraph of paragraphs) add(group,"p",paragraph.replace(
                /\{\{\w+\}\}/g, t("[inceleme bekliyor]", "[pending review]")));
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
            label.append(t(" Kullanım ve beta koşullarını okudum, kabul ediyorum.",
                " I have read and accept the terms of use and beta terms."));
            const noticeLabel = add(dialog,"label");
            const read = add(noticeLabel,"input");
            read.type = "checkbox";
            read.id = "privacy-read";
            noticeLabel.append(t(" KVKK ve gizlilik bildirimini okudum.",
                " I have read the privacy notice."));
            add(dialog,"small",t("Bu bildirim için açık rıza istenmiyor.",
                "Acknowledging the notice does not give consent."));
            add(dialog,"br");
            button(dialog,t("Çıkış","Exit"),() => call("decline"));
            const accept = button(dialog,t("Kabul et ve devam et","Accept and continue"),async () => {
                if (!agree.checked || !read.checked) return;
                info.record = await call("accept",lang);
                dialog.close();
                render();
                startSync();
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

    const notice = byId("beta-notice");
    notice.onclick = () => {
        openWorkspacePage("settings");
        root.scrollIntoView({block:"center"});
    };
    const day = 86400;
    let countdownTimer;
    function countdown(left) {
        const days = Math.ceil(left / day);
        return days === 1 ? t("Betanın son günü", "Last day of beta")
            : t("Beta · "+days+" gün kaldı", "Beta · "+days+" days left");
    }
    function updateNotice() {
        clearTimeout(countdownTimer);
        const now = Date.now()/1000;
        const left = info.betaEnd - now;
        const offline = info.betaUntil - now;
        let text = "";
        if (info.record && left > 0) {
            // The campaign clock is independent of the signed offline lease.
            const active = left <= 60*day;
            const next = active ? left - (Math.ceil(left/day)-1)*day : left - 60*day;
            countdownTimer = setTimeout(refreshCountdown, Math.min(next,day)*1000 + 50);
            if (active) {
                text = countdown(left);
                const label = root.querySelector("#beta-countdown");
                if (label) label.textContent = text;
                const week = root.querySelector("#beta-final-week");
                if (week) week.hidden = left > 7*day;
                if (info.plan !== "Beta" || offline <= 0)
                    text += t(" · Betayı etkinleştir", " · Activate beta");
                else if (offline < left && offline <= day)
                    text += t(" · Çevrimdışı süreyi yenile", " · Renew offline access");
            }
        }
        if (!text && info.record && info.paidUntil > now && info.paidUntil - now <= 3*86400)
            text = t("Lisansı yenilemek için bağlanın", "Connect to refresh licence");
        notice.hidden = !text;
        notice.textContent = text;
    }
    function refreshCountdown() {
        if (!info.record || !info.betaEnd) return;
        const left = info.betaEnd - Date.now()/1000;
        const active = left > 0 && left <= 60*day;
        if (active !== Boolean(root.querySelector("#beta-countdown"))) render();
        else updateNotice();
    }
    document.addEventListener("visibilitychange", () => {
        if (!document.hidden) refreshCountdown();
    });
    let deadline;
    let requestId = 0;
    function schedule() {
        clearTimeout(deadline);
        const remaining = (info.betaUntil || info.paidUntil || info.betaEnd) * 1000 - Date.now();
        if (remaining > 0 && remaining < 2e9)
            deadline = setTimeout(() => sync(false).catch(() => {}), remaining + 100);
    }
    async function sync(force) {
        const request = ++requestId;
        let response, failure;
        try { response = await call(force ? "refresh" : "sync"); }
        catch (error) { failure = error; response = await call("info"); }
        if (request !== requestId) return;
        const changed = response.plan !== info.plan;
        const renewed = response.betaUntil !== info.betaUntil || response.paidUntil !== info.paidUntil;
        info.paidUntil = response.paidUntil;
        info.plan = response.plan;
        info.betaUntil = response.betaUntil;
        schedule();
        updateNotice();
        if (changed) await showLicense();
        if (changed || renewed || (info.betaEnd && !root.querySelector("#plan-options") && Date.now() >= info.betaEnd * 1000)) render();
        if (failure) throw failure;
        if (changed) {
            result.textContent = t("Lisans güncellendi. Dosyalarınız korunuyor.", "Licence changed. Your files are preserved.");
        } else if (force) result.textContent = t("Kontrol tamamlandı.", "Check complete.");
    }
    function startSync() {
        clearInterval(timer);
        if (!info.server || !info.record) return;
        const check = () => sync(false).catch(() => {});
        check();
        timer = setInterval(check, 3600000);
    }
    function recovery(parent) {
        const panel = section(parent,t("Lisans kurtarma ve cihaz taşıma","Recovery and device transfer"));
        add(panel,"p",t("İlk satın alma işlem numaranızı girin. Kod satın alma adresine gönderilir ve 15 dakika geçerlidir.",
            "Enter the original purchase transaction ID. A code valid for 15 minutes goes to the buyer's email."));
        const txn = field(panel,t("İşlem numarası","Transaction ID"),false);
        button(panel,t("Kod gönder","Send code"),async () => {
            await call("request",txn.value.trim());
            result.textContent = t("Uygun bir kayıt varsa e-postanızı kontrol edin.", "Check your email if the purchase is eligible.");
        });
        const proof = field(panel,t("Doğrulama kodu","Verification code"));
        const list = add(panel,"div");
        button(panel,t("Cihazları göster","Show devices"),async () => {
            const { devices } = await call("devices",proof.value.trim());
            list.replaceChildren();
            const choices = add(list,"select");
            choices.setAttribute("aria-label",t("Kaldırılacak cihaz","Device to retire"));
            add(choices,"option",t("Mevcut cihazları koru","Keep current devices")).value = "";
            devices.forEach(id => { add(choices,"option",id + (id === info.device ? t(" · bu cihaz"," · this device") : "")).value = id; });
            add(list,"p",t("Eski kod geçersiz olur. Seçilen cihaz kalıcı olarak kaldırılır. 90 günde en fazla üç taşıma yapılabilir.",
                "This replaces your code. A selected device is permanently retired. Maximum three transfers per 90 days."));
            button(list,t("Yeni lisans kodu oluştur","Replace licence code"),async () => {
                if (!window.confirm(t("Eski kod değiştirilsin mi?","Replace your old code?") + " " + choices.selectedOptions[0].textContent)) return;
                const { code } = await call("recover",proof.value.trim(),choices.value || null);
                proof.value = "";
                list.replaceChildren();
                add(list,"p",t("Yeni kodu özel bir yere kaydedin. Tekrar gösterilmez.","Store this new code privately. It is shown only once."));
                add(list,"output",code);
                button(list,t("Gizle","Hide"),() => list.replaceChildren());
                await showLicense();
                info.plan = await window.__TAURI__.core.invoke("license_status");
            });
        });
    }
    function render() {
        guideButton.lang = lang;
        guideButton.textContent = t("Kullanım kılavuzu","User guide");
        updateNotice();
        root.replaceChildren();
        root.lang = lang;
        result.textContent = "";
        language(root, render);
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
        link.textContent = t("Paketleri karşılaştır","Compare plans");
        if (info.betaEnd) {
            const date = seconds => new Date(seconds * 1000).toLocaleString(lang);
            const remaining = info.betaEnd * 1000 - Date.now();
            if (remaining > 0) {
                if (remaining > 60*day*1000) {
                    add(root,"p",t("Beta başlangıcı · ", "Beta starts · ") + date(info.betaEnd-60*day));
                    return;
                }
                add(root,"p",countdown(remaining/1000)).id = "beta-countdown";
                add(root,"p",t("Ortak beta bitişi · ","Beta ends · ") + date(info.betaEnd));
                const week = add(root,"p",t("Son hafta. Beta bitince Free veya lisanslı paketiniz devam eder.","Final week. FileWorks will switch to Free or your licensed plan."));
                week.id = "beta-final-week";
                week.hidden = remaining > 7*day*1000;
                if (info.betaUntil) add(root,"p",t("Çevrimdışı erişim sonu · ","Offline access until · ") + date(info.betaUntil));
                else add(root,"p",t("Beta için internet bağlantısı gerekiyor. Free çevrimdışı çalışır.","Connect to activate or renew the beta. Free works offline."));
                button(root,t("Betayı kontrol et","Check beta"),() => sync(true));
                if (info.plan !== "Beta") return;
            } else add(root,"p",t("Beta sona erdi. Yeniden kurulum gerekmez.","Beta ended. No reinstall required."));
        }
        if (info.plan === "Beta") {
            add(root,"p",t("Ücretsiz beta · Tüm paket özellikleri açık. Ödeme gerekmez.","Free beta · All plan features are available without payment."));
            add(root,"p",t("GitHub’da öneriler ve hata bildirimleri herkese açıktır. Dosya yollarını ve kişisel bilgileri silin. Güvenlik sorunlarını e-postayla bildirin.",
                "GitHub issues are public. Remove paths and personal details. Report security issues by email."));
            const feedback = add(root,"output","https://github.com/OmerY1121/fileworks-releases/issues/new/choose");
            button(root,t("Bağlantıyı kopyala","Copy feedback link"),async () => {
                await navigator.clipboard.writeText(feedback.textContent);
                result.textContent = t("Bağlantı kopyalandı.","Link copied.");
            });
            return;
        }
        if (info.paidUntil && ["Personal","Pro"].includes(info.plan)) {
            add(root,"p",t("Çevrimdışı lisans erişimi sonu · ","Offline licence access until · ") +
                new Date(info.paidUntil*1000).toLocaleString(lang));
        }
        if (info.device) add(root,"p",t("Bu cihaz · ","This device · ") + info.device);
        const plans = section(root,t("Paketleri karşılaştır","Compare plans"));
        plans.id = "plan-options";
        const offers = add(plans,"div");
        offers.className = "offers";
        for (const [name, text] of [
            ["Free",t("Temel dosya işlemleri, analiz, doğrulama ve kurtarma","Basic operations, analysis, verification and recovery")],
            ["Personal · $29.99",t("2 cihaz · Free ve gelişmiş karşılaştırma, birleştirme ve toplu işlemler","2 devices · Free plus advanced comparison, merge and batch operations")],
            ["Pro · $59.99",t("3 cihaz · Personal, FileFlow ve DeliveryGuard paketleme","3 devices · Personal plus FileFlow and DeliveryGuard packaging")]
        ]) {
            const card = add(offers,"article");
            add(card,"strong",name);
            add(card,"p",text);
        }
        add(plans,"p",t("Önerilen tek seferlik USD fiyatları. Satış kapalı. Satışın ilk 30 günü Early Supporter · Personal $19.99 / Pro $39.99.",
            "Proposed one-time USD prices. Sales closed. Early Supporter for the first 30 days of sales · Personal $19.99 / Pro $39.99."));
        add(plans,"p",t("Ücretli özellikler her doğrulamadan sonra en fazla 30 gün çevrimdışı çalışır. Süre dolarsa internete bağlanıp lisansı kontrol edin. Free ve kurtarma açık kalır.",
            "Paid features work offline for up to 30 days after verification. Reconnect and check your licence to restore access. Free and recovery stay available."));
        if (info.server && !info.betaEnd) {
            add(plans,"p",t("Yalnızca test ödemesi için tarayıcıda açın.","Open in a browser for sandbox payments only."));
            add(plans,"output",info.server + "/sandbox");
        }
        if (!info.server) add(root,"p",t("Çevrimiçi lisans hizmeti bu derlemede yapılandırılmadı.","Online licensing is not configured in this build."));
        else {
            const input = field(root,t("Lisans kodu","Activation code"));
            button(root,t("Etkinleştir","Activate"),async () => {
                const code = input.value.trim();
                input.value = "";
                const updated = await call("activate",code);
                ++requestId;
                info.plan = updated.plan;
                info.paidUntil = updated.paidUntil;
                schedule();
                await showLicense();
                render();
                result.textContent = t("Lisans etkinleştirildi.","Licence activated.");
            });
            button(root,t("Lisansı kontrol et","Check licence"),() => sync(true));
            recovery(root);
        }
        if (native) {
            const offline = section(root,t("İmzalı yanıt yükle","Install signed response"));
            const token = field(offline,t("İmzalı belge","Signed document"));
            token.maxLength = 512;
            button(offline,t("Doğrula ve yükle","Verify and install"),async () => {
                const receipt = token.value;
                token.value = "";
                const updated = await call("install",receipt);
                ++requestId;
                info.plan = updated.plan;
                info.paidUntil = updated.paidUntil;
                schedule();
                await showLicense();
                render();
                result.textContent = t("Belge doğrulandı.","Document verified.");
            });
        }
    }
    byId("app-language").onchange = event => {
        lang = event.target.value;
        globalThis.setFileWorksLanguage(lang);
        render();
    };
    link.onclick = () => {
        openWorkspacePage("settings");
        const plans = root.querySelector("#plan-options");
        if (plans) { plans.open = true; plans.scrollIntoView(); }
    };
    if (native) {
        dialog.showModal();
        try {
            info = await call("info");
            if (!info.record) legal(true);
            else { dialog.close(); startSync(); }
        } catch {
            dialog.textContent = t("Lisans bilgileri okunamadı. Uygulamayı yeniden başlatın.","Unable to read licence details. Restart FileWorks.");
            return;
        }
    }
    render();
});
