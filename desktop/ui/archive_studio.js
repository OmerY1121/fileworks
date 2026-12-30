var fwText = globalThis.fwText ?? ((key, ...args) => args.length ? key.replace(/\{\}/g, () => args.shift()) : key);
(() => {
    "use strict";

    const operations = [
        {
            id: "create",
            title: fwText("Create archive"),
            description: fwText("Compress files and folders."),
            symbol: "archive"
        },
        {
            id: "extract",
            title: fwText("Extract files"),
            description: fwText("Unpack an archive into a folder."),
            symbol: "folder"
        },
        {
            id: "inspect",
            title: fwText("Archive contents"),
            description: fwText("View files and check for errors."),
            symbol: "file"
        },
        {
            id: "xray",
            title: fwText("Archive risks"),
            description: fwText("Analyze potential archive risks."),
            symbol: "recovery"
        },
        {
            id: "diff",
            title: fwText("Compare archives"),
            description: fwText("Compare archives and file contents."),
            symbol: "files"
        },
        {
            id: "verified",
            title: fwText("Archive checksums"),
            description: fwText("Create and verify SHA-256 manifests."),
            symbol: "hash"
        },
        {
            id: "simulate",
            title: fwText("Extraction preview"),
            description: fwText("Preview extraction without writing files."),
            symbol: "flow"
        },
        {
            id: "advise",
            title: fwText("Compression suggestions"),
            description: fwText("Find suitable compression settings."),
            symbol: "storage"
        }
    ];

    const panels = new Map();
    const basicOperations = new Set(["create", "extract", "inspect"]);
    let mountedController = null;

    function element(tag, className, text) {
        const node = document.createElement(tag);

        if (className) {
            node.className = className;
        }

        if (text !== undefined) {
            node.textContent = text;
        }

        return node;
    }

    function button(className, text, action) {
        const node = element("button", className, text);

        node.type = "button";
        node.addEventListener("click", action);

        return node;
    }

    function registerPanel(id, renderer) {
        if (!operations.some(operation => operation.id === id)) {
            throw new Error(fwText("Unknown archive panel"));
        }

        if (typeof renderer !== "function") {
            throw new TypeError(fwText("Invalid panel renderer"));
        }

        panels.set(id, renderer);
    }

    function mount(root) {
        if (!(root instanceof HTMLElement)) {
            throw new TypeError(fwText("Invalid archive view"));
        }

        const shell = element("section", "fw-archive-studio");

        const navigation = element(
            "nav",
            "fw-archive-navigation"
        );

        navigation.setAttribute(
            "aria-label",
            fwText("Archive operations")
        );

        const content = element(
            "div",
            "fw-archive-content"
        );
        const advanced = element("details", "fw-archive-advanced");
        const advancedControls = element("div", "fw-archive-advanced-actions");
        advanced.append(element("summary", "", fwText("Advanced tools")), advancedControls);

        const footer = element(
            "footer",
            "fw-archive-footer",
            fwText("Local processing · ZIP · TAR · TAR.GZ · GZIP")
        );

        let active = null;

        const navigationButtons = new Map();
        const panelBodies = new Map();

        function updateNavigation() {
            for (const [id, node] of navigationButtons) {
                const selected = id === active;

                node.classList.toggle("is-active", selected);

                node.setAttribute(
                    "aria-pressed",
                    String(selected)
                );
            }
        }

        function showHome() {
            active = null;
            advanced.open = false;

            updateNavigation();

            const grid = element(
                "div",
                "fw-archive-grid"
            );

            for (const operation of operations.filter(item => basicOperations.has(item.id))) {
                const card = button(
                    "fw-archive-card",
                    "",
                    () => open(operation.id)
                );

                const symbol = element(
                    "span",
                    "fw-archive-symbol"
                );

                symbol.setAttribute("aria-hidden", "true");
                symbol.innerHTML = icon(operation.symbol);

                const title = element(
                    "span",
                    "fw-archive-card-title",
                    operation.title
                );

                const description = element(
                    "span",
                    "fw-archive-muted",
                    operation.description
                );

                card.append(symbol, title, description);
                grid.append(card);
            }

            content.replaceChildren(grid);
        }

        function open(id) {
            const operation = operations.find(
                item => item.id === id
            );

            if (!operation) {
                return false;
            }

            active = id;
            if (!basicOperations.has(id)) advanced.open = true;

            updateNavigation();

            const panel = element(
                "section",
                "fw-archive-panel"
            );

            const title = element(
                "h2",
                "fw-archive-panel-title",
                operation.title
            );

            const back = button(
                "fw-archive-back",
                fwText("← Overview"),
                showHome
            );

            const body = panelBodies.get(id) || element(
                "div",
                "fw-archive-panel-body"
            );

            panel.append(
                back,
                title,
                element("small", "fw-archive-muted", operation.description),
                body
            );

            content.replaceChildren(panel);

            const renderer = panels.get(id);

            if (renderer && !panelBodies.has(id)) {
                renderer(body);
                panelBodies.set(id, body);
            } else if (!renderer) {
                body.append(
                    element(
                        "p",
                        "fw-archive-placeholder",
                        fwText("This operation panel is under development.")
                    )
                );
            }

            return true;
        }

        const overview = button(
            "fw-archive-nav-button",
            fwText("Overview"),
            showHome
        );

        navigationButtons.set(null, overview);
        navigation.append(overview);

        for (const operation of operations) {
            const node = button(
                "fw-archive-nav-button",
                operation.title,
                () => open(operation.id)
            );

            node.title = operation.description;
            navigationButtons.set(operation.id, node);
            (basicOperations.has(operation.id) ? navigation : advancedControls).append(node);
        }
        navigation.append(advanced);

        shell.append(
            navigation,
            content,
            footer
        );

        root.replaceChildren(shell);

        showHome();

        mountedController = Object.freeze({
            open,
            showHome,
            activeOperation: () => active
        });

        return mountedController;
    }

    globalThis.FileWorksArchiveStudio = Object.freeze({
        mount,
        registerPanel,
        controller: () => mountedController,
        operationIds: () => operations.map(item => item.id)
    });
})();


(() => {
    "use strict";

    if (typeof document === "undefined") {
        return;
    }

    const root = document.getElementById("archive-studio-view");

    if (root) {
        globalThis.FileWorksArchiveStudio.mount(root);
    }
})();
