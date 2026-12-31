import { randomUUID } from "node:crypto";
import { access } from "node:fs/promises";
import path from "node:path";
import type { ProviderAdapter } from "./adapters/adapter.js";
import { ChatGptAdapter } from "./adapters/chatgpt.js";
import { DeepSeekAdapter } from "./adapters/deepseek.js";
import { GeminiAdapter } from "./adapters/gemini.js";
import { PerplexityAdapter } from "./adapters/perplexity.js";
import { connectOverCdp } from "./cdp.js";
import { type LoginProvider, runCdpLogin } from "./login.js";
import { loadSyncState, saveSyncState } from "./state.js";
import type { ChatSummary, ExtractedChatPayload, ProviderId } from "./types.js";
import { compressZstd, withBackoff, writeAtomic } from "./utils/io.js";

interface CliOptions {
  cdpUrl: string;
  provider: ProviderId;
  outDir: string;
  cacheDir: string;
  statePath: string;
  saveFixtureChatId?: string;
  limit?: number;
  force: boolean;
  login: boolean;
  timeoutSec: number;
  userDataDir?: string;
  help: boolean;
}

function parseArgs(argv: string[]): CliOptions {
  const opts: CliOptions = {
    cdpUrl: process.env.CONNECTOME_CDP_URL || "http://127.0.0.1:9222",
    provider: "gemini",
    outDir: path.resolve("../../.archive"),
    cacheDir: path.resolve("../../.local_cache"),
    statePath: path.resolve(".state.json"),
    force: false,
    login: false,
    timeoutSec: 180,
    help: false,
  };

  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    const next = argv[i + 1];
    switch (arg) {
      case "--cdp-url":
        if (next) {
          opts.cdpUrl = next;
          i++;
        }
        break;
      case "--provider":
        if (next) {
          opts.provider = next as ProviderId;
          i++;
        }
        break;
      case "--out":
        if (next) {
          opts.outDir = path.resolve(next);
          i++;
        }
        break;
      case "--cache":
        if (next) {
          opts.cacheDir = path.resolve(next);
          i++;
        }
        break;
      case "--state":
        if (next) {
          opts.statePath = path.resolve(next);
          i++;
        }
        break;
      case "--save-fixture":
        if (next) {
          opts.saveFixtureChatId = next;
          i++;
        }
        break;
      case "--limit":
        if (next) {
          opts.limit = Number.parseInt(next, 10);
          i++;
        }
        break;
      case "--force":
        opts.force = true;
        break;
      case "--login":
        opts.login = true;
        break;
      case "--timeout-sec":
        if (next) {
          const parsed = Number.parseInt(next, 10);
          if (Number.isFinite(parsed) && parsed > 0) opts.timeoutSec = parsed;
          i++;
        }
        break;
      case "--user-data-dir":
        if (next) {
          opts.userDataDir = path.resolve(next);
          i++;
        }
        break;
      case "--help":
      case "-h":
        opts.help = true;
        break;
    }
  }
  return opts;
}

function printHelp(): void {
  console.log(`@ai-archive/bulk-cdp

Usage:
  node dist/index.js [options]

Options:
  --cdp-url <url>           Chrome CDP endpoint (default: http://127.0.0.1:9222)
  --provider <name>         Provider adapter: gemini | chatgpt (default: gemini)
  --out <dir>               Archive output directory (<ARCHIVE_DIR>)
  --cache <dir>             Local cache directory (<LOCAL_CACHE_DIR>)
  --state <file>            Checkpoint state JSON path (default: .state.json)
  --save-fixture <chat_id>  Dump raw batchexecute + DOM snapshot to fixtures/ and exit
  --limit <n>               Max chats to process
  --force                   Ignore incremental updatedAt check
  --help, -h                Show this help
`);
}

function getAdapter(provider: ProviderId): ProviderAdapter {
  switch (provider) {
    case "gemini":
      return new GeminiAdapter();
    case "chatgpt":
      return new ChatGptAdapter();
    case "deepseek":
      return new DeepSeekAdapter();
    case "perplexity":
      return new PerplexityAdapter();
    default:
      throw new Error(`Provider '${provider}' is not implemented yet.`);
  }
}

async function ensureManifest(outDir: string): Promise<void> {
  const manifestPath = path.join(outDir, "manifest.json");
  try {
    await access(manifestPath);
  } catch {
    const now = new Date().toISOString();
    const manifest = {
      schema_version: 1,
      archive_id: randomUUID(),
      created_at: now,
      updated_at: now,
      app_version: "0.2.0",
    };
    await writeAtomic(manifestPath, JSON.stringify(manifest, null, 2));
  }
}

async function persistExtractedPayload(
  outDir: string,
  cacheDir: string,
  payload: ExtractedChatPayload,
): Promise<void> {
  await ensureManifest(outDir);

  // 1. Write immutable media assets
  for (const asset of payload.assets) {
    const target = path.join(outDir, asset.relativePath);
    await writeAtomic(target, asset.bytes);
  }

  // 2. Write immutable widgets
  for (const widget of payload.widgets) {
    const target = path.join(outDir, widget.relativePath);
    await writeAtomic(target, widget.htmlContent);
  }

  // 3. Write canonical ChatDocument JSON
  const chatPath = path.join(outDir, "chats", `${payload.chat.id}.json`);
  await writeAtomic(chatPath, JSON.stringify(payload.chat, null, 2));

  // 4. Write compressed raw dump (.raw.json.zst) into <LOCAL_CACHE_DIR>/raw_archive/
  const rawDump = JSON.stringify({
    capturedAt: new Date().toISOString(),
    chatId: payload.chat.id,
    rawCaptures: payload.rawCaptures,
    domFallbackSnapshot: payload.domFallbackSnapshot,
  });
  const zstBytes = compressZstd(rawDump);
  const rawPath = path.join(cacheDir, "raw_archive", `${payload.chat.id}.raw.json.zst`);
  await writeAtomic(rawPath, zstBytes);
}

async function main(): Promise<void> {
  const opts = parseArgs(process.argv.slice(2));
  if (opts.help) {
    printHelp();
    return;
  }

  if (opts.login) {
    const allowed: LoginProvider[] = ["gemini", "chatgpt", "deepseek", "perplexity", "grok"];
    if (!allowed.includes(opts.provider as LoginProvider)) {
      throw new Error(`--login supports only: ${allowed.join(", ")}`);
    }
    const result = await runCdpLogin({
      provider: opts.provider as LoginProvider,
      cdpUrl: opts.cdpUrl,
      timeoutSec: opts.timeoutSec,
      userDataDir: opts.userDataDir,
    });
    // Protocol output strictly on stdout; diagnostics go to stderr.
    process.stdout.write(JSON.stringify(result) + "\n");
    return;
  }

  const adapter = getAdapter(opts.provider);
  console.log(`[bulk-cdp] Connecting to Chrome CDP at ${opts.cdpUrl}...`);
  const cdp = await connectOverCdp(opts.cdpUrl);

  try {
    if (opts.saveFixtureChatId) {
      const chatId = opts.saveFixtureChatId;
      console.log(`[bulk-cdp] Saving fixture for chat '${chatId}'...`);
      const summary: ChatSummary = {
        externalId: chatId,
        title: `Fixture ${chatId}`,
        updatedAt: new Date().toISOString(),
      };
      const payload = await withBackoff(
        () => adapter.extractChat(cdp.page, summary, { downloadAssets: false }),
        {
          onRetry: (attempt, err, delayMs) =>
            console.warn(`[bulk-cdp] Retry ${attempt} in ${delayMs}ms:`, err),
        },
      );

      const fixturePath = path.resolve("fixtures", `${opts.provider}_${chatId}.fixture.json`);
      await writeAtomic(
        fixturePath,
        JSON.stringify(
          {
            provider: opts.provider,
            externalId: chatId,
            capturedAt: new Date().toISOString(),
            rawCaptures: payload.rawCaptures,
            domFallbackSnapshot: payload.domFallbackSnapshot,
            parsedChat: payload.chat,
          },
          null,
          2,
        ),
      );
      console.log(`[bulk-cdp] Fixture saved to ${fixturePath}`);
      return;
    }

    const state = await loadSyncState(opts.statePath, opts.provider);
    const chats = await withBackoff(() => adapter.listChats(cdp.page, { limit: opts.limit }), {
      onRetry: (attempt, err, delayMs) =>
        console.warn(`[bulk-cdp] listChats retry ${attempt} in ${delayMs}ms:`, err),
    });

    console.log(`[bulk-cdp] Discovered ${chats.length} chats for ${opts.provider}.`);

    for (const summary of chats) {
      const prev = state.chats[summary.externalId];
      if (!opts.force && prev?.status === "ok" && prev.updatedAt === summary.updatedAt) {
        console.log(`[bulk-cdp] Skip unchanged: ${summary.externalId}`);
        continue;
      }

      console.log(`[bulk-cdp] Extracting: ${summary.externalId} (${summary.title})`);
      try {
        const payload = await withBackoff(
          () => adapter.extractChat(cdp.page, summary, { downloadAssets: true }),
          {
            onRetry: (attempt, err, delayMs) =>
              console.warn(`[bulk-cdp] Retry ${attempt} for ${summary.externalId} in ${delayMs}ms:`, err),
          },
        );

        await persistExtractedPayload(opts.outDir, opts.cacheDir, payload);

        state.chats[summary.externalId] = {
          updatedAt: summary.updatedAt,
          contentHash: payload.chat.content_hash,
          syncedAt: new Date().toISOString(),
          status: "ok",
        };
        await saveSyncState(opts.statePath, state);
      } catch (err) {
        const msg = err instanceof Error ? err.message : String(err);
        console.error(`[bulk-cdp] Failed ${summary.externalId}: ${msg}`);
        state.chats[summary.externalId] = {
          updatedAt: prev?.updatedAt ?? "",
          contentHash: prev?.contentHash ?? "",
          syncedAt: new Date().toISOString(),
          status: "error",
          lastError: msg,
        };
        await saveSyncState(opts.statePath, state);
      }
    }

    console.log(`[bulk-cdp] Sync complete.`);
  } finally {
    if (cdp.closePageOnExit) {
      await cdp.page.close().catch(() => {});
    }
    await cdp.browser.close().catch(() => {});
  }
}

main().catch((err) => {
  console.error("[bulk-cdp] Fatal error:", err);
  process.exitCode = 1;
});
