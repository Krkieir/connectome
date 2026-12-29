import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import ts from "typescript";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const i18nDir = path.resolve(__dirname, "../src/i18n");
const localesDir = path.join(i18nDir, "locales");

// Detect classic UTF-8 mojibake (UTF-8 Cyrillic decoded as Windows-1251 or Latin-1)
// and Unicode replacement characters.
const MOJIBAKE_RE = /\uFFFD|Р[А-Яа-яЁё]\s?С[А-Яа-яЁё]|Ð[\u0080-\u00BF]|Ñ[\u0080-\u00BF]/;
const PLACEHOLDER_RE = /\{(\w+)\}/g;

function extractPlaceholders(value) {
  const vars = new Set();
  for (const m of value.matchAll(PLACEHOLDER_RE)) {
    vars.add(m[1]);
  }
  return [...vars].sort();
}

function loadLocaleExports(filePath) {
  const source = readFileSync(filePath, "utf8");
  const { outputText } = ts.transpileModule(source, {
    fileName: filePath,
    compilerOptions: {
      module: ts.ModuleKind.CommonJS,
      target: ts.ScriptTarget.ES2022,
    },
  });
  const mod = { exports: {} };
  const sandbox = {
    module: mod,
    exports: mod.exports,
    require: () => {
      throw new Error(`Unexpected runtime require in locale file: ${filePath}`);
    },
  };
  vm.runInNewContext(outputText, sandbox, { filename: filePath });
  return { source, exports: mod.exports };
}

function checkEncoding(relPath, content, errors) {
  if (content.charCodeAt(0) === 0xfeff) {
    errors.push(`${relPath}: unexpected UTF-8 BOM`);
  }
  const lines = content.split(/\r?\n/);
  for (let i = 0; i < lines.length; i++) {
    const m = lines[i].match(MOJIBAKE_RE);
    if (m) {
      errors.push(`${relPath}:${i + 1}: possible mojibake / replacement char (${JSON.stringify(m[0])})`);
    }
  }
}

const errors = [];
let totalKeys = 0;

// Check index.ts encoding too.
const indexPath = path.join(i18nDir, "index.ts");
checkEncoding("src/i18n/index.ts", readFileSync(indexPath, "utf8"), errors);

const files = readdirSync(localesDir)
  .filter((f) => f.endsWith(".ts"))
  .sort();

if (files.length === 0) {
  errors.push("No locale files found in src/i18n/locales/");
}

for (const file of files) {
  const fullPath = path.join(localesDir, file);
  const relPath = `src/i18n/locales/${file}`;
  const { source, exports } = loadLocaleExports(fullPath);

  checkEncoding(relPath, source, errors);

  const dictEntries = Object.entries(exports).filter(
    ([, val]) => val && typeof val === "object" && "ru" in val && "en" in val,
  );
  if (dictEntries.length !== 1) {
    errors.push(`${relPath}: expected exactly 1 exported { ru, en } dictionary, found ${dictEntries.length}`);
    continue;
  }

  const [dictName, dict] = dictEntries[0];
  const ru = dict.ru;
  const en = dict.en;
  const ruKeys = Object.keys(ru);
  const enKeys = Object.keys(en);
  const ruSet = new Set(ruKeys);
  const enSet = new Set(enKeys);

  for (const key of ruKeys) {
    if (!enSet.has(key)) {
      errors.push(`${relPath} (${dictName}): key "${key}" missing in en`);
    }
  }
  for (const key of enKeys) {
    if (!ruSet.has(key)) {
      errors.push(`${relPath} (${dictName}): key "${key}" missing in ru`);
    }
  }

  for (const key of ruKeys) {
    const ruVal = ru[key];
    const enVal = en[key];
    if (typeof ruVal !== "string" || ruVal.trim().length === 0) {
      errors.push(`${relPath} (${dictName}): ru.${key} is empty or not a string`);
    }
    if (enSet.has(key) && (typeof enVal !== "string" || enVal.trim().length === 0)) {
      errors.push(`${relPath} (${dictName}): en.${key} is empty or not a string`);
    }
    if (typeof ruVal === "string" && typeof enVal === "string") {
      const ruVars = extractPlaceholders(ruVal);
      const enVars = extractPlaceholders(enVal);
      if (ruVars.join(",") !== enVars.join(",")) {
        errors.push(
          `${relPath} (${dictName}): placeholder mismatch for "${key}" (ru: [${ruVars.join(", ")}], en: [${enVars.join(", ")}])`,
        );
      }
    }
  }

  totalKeys += ruKeys.length;
}

if (errors.length > 0) {
  console.error(`i18n check failed with ${errors.length} issue(s):`);
  for (const err of errors) {
    console.error(`  - ${err}`);
  }
  process.exit(1);
}

console.log(`i18n check passed: ${files.length} locale file(s), ${totalKeys} key(s) verified (UTF-8, parity, non-empty, placeholders).`);
