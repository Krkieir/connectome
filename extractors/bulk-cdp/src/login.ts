import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import path from "node:path";
import { chromium } from "playwright";

export type LoginProvider = "gemini" | "chatgpt" | "deepseek" | "perplexity" | "grok";

export interface LoginOptions {
  provider: LoginProvider;
  cdpUrl: string;
  timeoutSec: number;
  userDataDir?: string;
}

export interface LoginResult {
  provider: LoginProvider;
  cookie_header: string;
  bearer_token: string | null;
  access_token: string | null;
  user_agent: string;
  email: string | null;
  label: string | null;
}

const PROVIDER_CONFIG: Record<
  LoginProvider,
  { url: string; hostPart: string; cookieOrigins: string[] }
> = {
  gemini: {
    url: "https://gemini.google.com/app",
    hostPart: "gemini.google.com",
    cookieOrigins: ["https://gemini.google.com", "https://accounts.google.com"],
  },
  chatgpt: {
    url: "https://chatgpt.com/",
    hostPart: "chatgpt.com",
    cookieOrigins: ["https://chatgpt.com"],
  },
  deepseek: {
    url: "https://chat.deepseek.com/",
    hostPart: "chat.deepseek.com",
    cookieOrigins: ["https://chat.deepseek.com"],
  },
  perplexity: {
    url: "https://www.perplexity.ai/",
    hostPart: "perplexity.ai",
    cookieOrigins: ["https://www.perplexity.ai"],
  },
  grok: {
    url: "https://grok.com/",
    hostPart: "grok.com",
    cookieOrigins: ["https://grok.com"],
  },
};

function findSystemChrome(): string | null {
  const envPath = process.env.CONNECTOME_CHROME_PATH?.trim();
  if (envPath && existsSync(envPath)) return envPath;

  const candidates =
    process.platform === "win32"
      ? [
          "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
          "C:\\Program Files (x86)\\Google\\Chrome\\Application\\chrome.exe",
          path.join(
            process.env.LOCALAPPDATA ?? "",
            "Google\\Chrome\\Application\\chrome.exe",
          ),
          "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
        ]
      : process.platform === "darwin"
        ? [
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            "/Applications/Chromium.app/Contents/MacOS/Chromium",
          ]
        : [
            "/usr/bin/google-chrome",
            "/usr/bin/chromium",
            "/usr/bin/chromium-browser",
          ];

  return candidates.find((p) => p && existsSync(p)) ?? null;
}

function defaultUserDataDir(): string {
  const envDir = process.env.CONNECTOME_CDP_PROFILE_DIR?.trim();
  if (envDir) return envDir;
  if (process.platform === "win32" && process.env.LOCALAPPDATA) {
    return path.join(process.env.LOCALAPPDATA, "ConnectomeChromeCDP");
  }
  return path.join(process.env.HOME ?? ".", ".connectome-chrome-cdp");
}

async function isCdpReachable(cdpUrl: string): Promise<boolean> {
  try {
    const resp = await fetch(`${cdpUrl.replace(/\/$/, "")}/json/version`, {
      signal: AbortSignal.timeout(1500),
    });
    return resp.ok;
  } catch {
    return false;
  }
}

async function ensureChromeCdp(cdpUrl: string, userDataDir?: string): Promise<void> {
  if (await isCdpReachable(cdpUrl)) return;

  let port = "9222";
  try {
    const u = new URL(cdpUrl);
    if (u.hostname !== "127.0.0.1" && u.hostname !== "localhost") {
      throw new Error(
        `Remote CDP ${cdpUrl} is unreachable. Start Chrome with --remote-debugging-port on that host or use manual cookie/token login.`,
      );
    }
    if (u.port) port = u.port;
  } catch (err) {
    if (err instanceof Error && err.message.startsWith("Remote CDP")) throw err;
  }

  const chrome = findSystemChrome();
  if (!chrome) {
    throw new Error(
      "System Chrome/Chromium not found. Set CONNECTOME_CDP_URL to a running Chrome CDP endpoint, or paste Cookie/Token manually.",
    );
  }
  if (process.platform === "linux" && !process.env.DISPLAY && !process.env.WAYLAND_DISPLAY) {
    throw new Error(
      "No graphical display (DISPLAY/WAYLAND_DISPLAY) available on this server. Use manual Cookie/Token login or point CONNECTOME_CDP_URL to your desktop Chrome.",
    );
  }

  const profileDir = userDataDir?.trim() || defaultUserDataDir();
  console.error(`[cdp-login] Starting local browser: ${chrome} (port ${port})`);
  const child = spawn(
    chrome,
    [`--remote-debugging-port=${port}`, `--user-data-dir=${profileDir}`, "--no-first-run"],
    { detached: true, stdio: "ignore" },
  );
  child.unref();

  for (let i = 0; i < 30; i++) {
    await new Promise((r) => setTimeout(r, 500));
    if (await isCdpReachable(cdpUrl)) return;
  }
  throw new Error(
    `Timed out waiting for Chrome CDP at ${cdpUrl}. Ensure Chrome started or paste Cookie/Token manually.`,
  );
}

/**
 * Attaches to a visible Chrome window over CDP, opens the requested provider tab,
 * waits for the user to finish signing in (and any CAPTCHA/Cloudflare checks manually),
 * and returns session cookies + token + detected email as structured JSON.
 * Never logs cookie/token values and never attempts to bypass anti-bot protections.
 */
export async function runCdpLogin(opts: LoginOptions): Promise<LoginResult> {
  const cfg = PROVIDER_CONFIG[opts.provider];
  await ensureChromeCdp(opts.cdpUrl, opts.userDataDir);

  const browser = await chromium.connectOverCDP(opts.cdpUrl);
  const ctx = browser.contexts()[0];
  if (!ctx) {
    await browser.close();
    throw new Error("Chrome CDP has no active browser context.");
  }

  const existing = ctx.pages().find((p) => p.url().includes(cfg.hostPart));
  const createdTab = !existing;
  const page = existing ?? (await ctx.newPage());

  try {
    if (!existing) {
      await page.goto(cfg.url, { waitUntil: "domcontentloaded", timeout: 30000 }).catch(() => {});
    }
    await page.bringToFront().catch(() => {});
    console.error(`[cdp-login] Waiting up to ${opts.timeoutSec}s for ${opts.provider} login...`);

    const deadline = Date.now() + opts.timeoutSec * 1000;
    while (Date.now() < deadline) {
      const probe = await probeProviderSession(page, opts.provider).catch(() => null);
      if (probe && probe.ready) {
        const cookies = await ctx.cookies(cfg.cookieOrigins);
        const cookieHeader = cookies.map((c) => `${c.name}=${c.value}`).join("; ");
        const userAgent = await page.evaluate(() => navigator.userAgent).catch(() => "");
        return {
          provider: opts.provider,
          cookie_header: cookieHeader,
          bearer_token: probe.bearerToken ?? null,
          access_token: probe.accessToken ?? null,
          user_agent: userAgent,
          email: probe.email ?? null,
          label: probe.email ?? probe.label ?? null,
        };
      }
      await new Promise((r) => setTimeout(r, 1500));
    }

    throw new Error(
      `Login timeout (${opts.timeoutSec}s) waiting for authenticated ${opts.provider} session in browser.`,
    );
  } finally {
    if (createdTab) {
      await page.close().catch(() => {});
    }
    await browser.close().catch(() => {});
  }
}

async function probeProviderSession(
  page: import("playwright").Page,
  provider: LoginProvider,
): Promise<{
  ready: boolean;
  bearerToken?: string | null;
  accessToken?: string | null;
  email?: string | null;
  label?: string | null;
}> {
  if (provider === "deepseek") {
    return page.evaluate(async () => {
      let token: string | null = null;
      try {
        const raw = localStorage.getItem("userToken");
        if (raw) {
          const parsed = JSON.parse(raw);
          token = typeof parsed === "string" ? parsed : parsed?.value ?? null;
        }
      } catch {
        token = localStorage.getItem("userToken");
      }
      if (!token) return { ready: false };
      const r = await fetch("/api/v0/users/current", {
        credentials: "include",
        headers: { Authorization: `Bearer ${token}` },
      });
      if (!r.ok) return { ready: false };
      const j = await r.json();
      const biz = j?.data?.biz_data;
      if (!biz?.id) return { ready: false };
      const email = biz.email || biz.id_profile?.email || null;
      const label = email || biz.id_profile?.name || null;
      return { ready: true, bearerToken: token, email, label };
    });
  }

  if (provider === "perplexity") {
    return page.evaluate(async () => {
      const r = await fetch("/api/auth/session", { credentials: "include" });
      if (!r.ok) return { ready: false };
      const j = await r.json();
      if (!j?.user?.id && !j?.user?.email) return { ready: false };
      const email = j.user.email || null;
      const label = email || j.user.username || null;
      return { ready: true, email, label };
    });
  }

  if (provider === "grok") {
    return page.evaluate(async () => {
      const r = await fetch("/api/auth/session", { credentials: "include" });
      if (!r.ok) return { ready: false };
      const j = await r.json();
      const s = j?.session;
      if (!s?.userId && !s?.email) return { ready: false };
      const email = s.email || s.googleEmail || null;
      const label = email || s.xUsername || s.givenName || null;
      return { ready: true, email, label };
    });
  }

  if (provider === "chatgpt") {
    return page.evaluate(async () => {
      const r = await fetch("/api/auth/session", { credentials: "include" });
      if (!r.ok) return { ready: false };
      const j = await r.json();
      if (!j?.accessToken) return { ready: false };
      const email = j.user?.email || null;
      const label = email || j.user?.name || null;
      return { ready: true, accessToken: j.accessToken, email, label };
    });
  }

  // gemini
  return page.evaluate(async () => {
    const html = document.documentElement.innerHTML;
    const hasToken = html.includes("SNlM0e");
    if (!hasToken) return { ready: false };
    const emailMatch = html.match(/[a-zA-Z0-9._%+-]+@gmail\.com/);
    const email = emailMatch ? emailMatch[0] : null;
    return { ready: true, email, label: email };
  });
}
