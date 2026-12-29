import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, "../../..");

function findServerBin() {
  if (process.env.CONNECTOME_SERVER_BIN && existsSync(process.env.CONNECTOME_SERVER_BIN)) {
    return process.env.CONNECTOME_SERVER_BIN;
  }
  const exe = process.platform === "win32" ? ".exe" : "";
  const candidates = [
    path.join(repoRoot, "target", "debug", `connectome-server${exe}`),
    path.join(repoRoot, "target", "release", `connectome-server${exe}`),
  ];
  for (const c of candidates) {
    if (existsSync(c)) return c;
  }
  throw new Error(`connectome-server binary not found. Checked:\n${candidates.join("\n")}`);
}

function getFreePort() {
  return new Promise((resolve, reject) => {
    const srv = net.createServer();
    srv.unref();
    srv.on("error", reject);
    srv.listen(0, "127.0.0.1", () => {
      const addr = srv.address();
      const port = typeof addr === "object" && addr ? addr.port : 0;
      srv.close((err) => (err ? reject(err) : resolve(port)));
    });
  });
}

function sha256Hex(content) {
  return createHash("sha256").update(content).digest("hex");
}

function createSyntheticArchive(archiveDir) {
  mkdirSync(path.join(archiveDir, "chats"), { recursive: true });
  mkdirSync(path.join(archiveDir, "annotations"), { recursive: true });
  mkdirSync(path.join(archiveDir, "widgets"), { recursive: true });

  const widgetHtml = `<!doctype html><html><body><div id="smoke-widget">WidgetCanvasOK</div></body></html>`;
  const widgetHash = sha256Hex(widgetHtml);
  writeFileSync(path.join(archiveDir, "widgets", `${widgetHash}.html`), widgetHtml, "utf8");

  const chat = {
    schema_version: 1,
    id: "gemini_smoke1",
    external_id: "smoke1",
    provider: "gemini",
    title: "Smoke Test Architecture",
    model: "gemini-2.5-pro",
    created_at: "2026-01-10T10:00:00Z",
    updated_at: "2026-01-10T10:05:00Z",
    source_url: null,
    content_hash: sha256Hex("gemini_smoke1"),
    root_ids: ["n1"],
    active_leaf_id: "n2",
    nodes: {
      n1: {
        id: "n1",
        parent_id: null,
        children_ids: ["n2"],
        role: "user",
        timestamp: "2026-01-10T10:00:00Z",
        thinking: null,
        content_md: "Explain QuantumSmoke verification flow.",
        attachments: [],
        widgets: [],
      },
      n2: {
        id: "n2",
        parent_id: "n1",
        children_ids: [],
        role: "assistant",
        timestamp: "2026-01-10T10:01:00Z",
        thinking: "Checking synthetic widget and search index.",
        content_md: "Here is the **QuantumSmoke** summary and an interactive preview widget.",
        attachments: [],
        widgets: [
          {
            id: "w1",
            sha256: widgetHash,
            title: "Smoke Preview Widget",
            kind: "html",
            relative_path: `widgets/${widgetHash}.html`,
            vendor_hashes: [],
          },
        ],
      },
    },
  };

  writeFileSync(
    path.join(archiveDir, "chats", "gemini_smoke1.json"),
    JSON.stringify(chat, null, 2),
    "utf8",
  );
  writeFileSync(
    path.join(archiveDir, "annotations", "gemini_smoke1.json"),
    JSON.stringify(
      {
        schema_version: 1,
        chat_id: "gemini_smoke1",
        tags: ["smoke", "architecture"],
        notes_md: "Synthetic test annotation",
        pinned: true,
        custom_title: null,
        manual_links: [],
        updated_at: "2026-01-10T10:06:00Z",
      },
      null,
      2,
    ),
    "utf8",
  );
}

async function launchBrowser() {
  try {
    return await chromium.launch({ headless: true });
  } catch {
    for (const channel of ["chrome", "msedge"]) {
      try {
        return await chromium.launch({ headless: true, channel });
      } catch {
        // try next installed browser channel
      }
    }
    throw new Error("No Chromium/Chrome/Edge browser found for Playwright smoke test.");
  }
}

async function waitForHealth(baseUrl, timeoutMs = 15000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const res = await fetch(`${baseUrl}/api/v1/config`);
      if (res.ok) return;
    } catch {
      // retry until ready
    }
    await new Promise((r) => setTimeout(r, 150));
  }
  throw new Error(`Timed out waiting for server at ${baseUrl}`);
}

async function main() {
  const serverBin = findServerBin();
  const port = await getFreePort();
  const baseUrl = `http://127.0.0.1:${port}`;
  const tmpRoot = mkdtempSync(path.join(os.tmpdir(), "connectome-smoke-"));
  const archiveDir = path.join(tmpRoot, "archive");
  const cacheDir = path.join(tmpRoot, "cache");
  mkdirSync(cacheDir, { recursive: true });
  createSyntheticArchive(archiveDir);

  let serverLogs = "";
  const proc = spawn(
    serverBin,
    [
      "--host",
      "127.0.0.1",
      "--port",
      String(port),
      "--archive-dir",
      archiveDir,
      "--cache-dir",
      cacheDir,
      "--no-auth",
    ],
    { stdio: ["ignore", "pipe", "pipe"] },
  );
  proc.stdout.on("data", (d) => (serverLogs += d.toString()));
  proc.stderr.on("data", (d) => (serverLogs += d.toString()));

  let browser;
  try {
    await waitForHealth(baseUrl);
    browser = await launchBrowser();
    const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
    const page = await context.newPage();

    const pageErrors = [];
    page.on("pageerror", (err) => pageErrors.push(err.message));

    // 1. Home page loads in English
    await page.addInitScript(() => {
      if (!window.localStorage.getItem("connectome.locale")) {
        window.localStorage.setItem("connectome.locale", "en");
      }
    });
    await page.goto(baseUrl, { waitUntil: "networkidle" });
    const langEn = await page.evaluate(() => document.documentElement.lang);
    assert.equal(langEn, "en", "Expected document.documentElement.lang to be 'en'");

    // 2. Switch locale to Russian and verify document lang + UI update
    await page.evaluate(() => {
      window.localStorage.setItem("connectome.locale", "ru");
    });
    await page.reload({ waitUntil: "networkidle" });
    const langRu = await page.evaluate(() => document.documentElement.lang);
    assert.equal(langRu, "ru", "Expected document.documentElement.lang to be 'ru'");

    // 3. Open Archive view and verify synthetic chat appears
    const archiveTab = page.getByRole("button", { name: /Архив/i }).first();
    await archiveTab.click();
    const chatItem = page.getByText("Smoke Test Architecture").first();
    await chatItem.waitFor({ timeout: 10000 });

    // 4. Open synthetic chat and verify message content + sandboxed widget iframe
    await chatItem.click();
    await page.getByText("QuantumSmoke").first().waitFor({ timeout: 10000 });
    const iframe = page.locator("iframe").first();
    await iframe.waitFor({ timeout: 10000 });
    const frame = iframe.contentFrame();
    await frame.locator("#smoke-widget").waitFor({ timeout: 10000 });
    const widgetText = await frame.locator("#smoke-widget").textContent();
    assert.equal(widgetText?.trim(), "WidgetCanvasOK", "Widget iframe did not render expected content");

    // 5. Search modal finds the synthetic chat
    await page.keyboard.press("Control+k");
    const searchInput = page.locator(".gem-search-modal-input").first();
    await searchInput.waitFor({ timeout: 5000 });
    await searchInput.fill("QuantumSmoke");
    await page.locator(".gem-search-modal").getByText("Smoke Test Architecture").first().waitFor({ timeout: 10000 });

    assert.equal(pageErrors.length, 0, `Unexpected page errors:\n${pageErrors.join("\n")}`);
    console.log("UI smoke test passed (home, ru/en locale, archive, chat, widget iframe, search).");
  } catch (err) {
    console.error("Server logs:\n", serverLogs);
    throw err;
  } finally {
    if (browser) await browser.close();
    proc.kill("SIGTERM");
    await new Promise((r) => setTimeout(r, 250));
    rmSync(tmpRoot, { recursive: true, force: true });
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
