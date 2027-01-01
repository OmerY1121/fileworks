"use strict";

const http = require("node:http");
const fs = require("node:fs/promises");
const path = require("node:path");

const HOST = "127.0.0.1";
const PORT = 4179;

const root = path.resolve(__dirname, "../ui");

const contentTypes = {
    ".html": "text/html; charset=utf-8",
    ".js": "text/javascript; charset=utf-8",
    ".css": "text/css; charset=utf-8",
    ".json": "application/json; charset=utf-8",
    ".svg": "image/svg+xml",
    ".png": "image/png",
    ".ico": "image/x-icon"
};

function send(response, status, content, type = "text/plain") {
    response.writeHead(status, {
        "Content-Type": type,
        "Cache-Control": "no-store",
        "X-Content-Type-Options": "nosniff"
    });

    response.end(content);
}

const server = http.createServer(async (request, response) => {
    if (request.method !== "GET") {
        send(response, 405, "Method not allowed");
        return;
    }

    try {
        const url = new URL(
            request.url,
            `http://${HOST}:${PORT}`
        );

        if (url.pathname === "/health") {
            send(response, 200, "OK");
            return;
        }

        const name = url.pathname === "/"
            ? "index.html"
            : decodeURIComponent(url.pathname.slice(1));

        // Serve only frontend assets from the existing UI folder.
        if (!/^[a-zA-Z0-9_-]+\.[a-zA-Z0-9]+$/.test(name)) {
            send(response, 404, "Not found");
            return;
        }

        const extension = path.extname(name);
        const type = contentTypes[extension];

        if (!type) {
            send(response, 404, "Not found");
            return;
        }

        const file = path.join(root, name);

        const metadata = await fs.lstat(file);

        if (!metadata.isFile() || metadata.isSymbolicLink()) {
            send(response, 404, "Not found");
            return;
        }

        const content = await fs.readFile(file);

        send(response, 200, content, type);
    } catch (error) {
        if (error.code === "ENOENT") {
            send(response, 404, "Not found");
        } else {
            send(response, 500, "Test server error");
        }
    }
});

server.listen(PORT, HOST, () => {
    console.log(`Fileonaut GUI test server: http://${HOST}:${PORT}`);
});

function shutdown() {
    server.close(() => process.exit(0));
}

process.on("SIGINT", shutdown);
process.on("SIGTERM", shutdown);
