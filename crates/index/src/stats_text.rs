//! Pure text-analysis and statistical helpers used by `stats.rs`.

/// Counts Cyrillic letters and all other Unicode scalar values.
pub fn count_cyrillic_and_other(text: &str) -> (i64, i64) {
    let mut cyr = 0i64;
    let mut other = 0i64;
    for ch in text.chars() {
        if ('\u{0400}'..='\u{04FF}').contains(&ch) {
            cyr += 1;
        } else {
            other += 1;
        }
    }
    (cyr, other)
}

/// Estimates token count from `(cyrillic_chars, other_chars)`.
/// Cyrillic uses ~2.5 chars/token; Latin, digits, punctuation, and code use ~4.0 chars/token.
pub fn estimate_tokens_from_counts(cyrillic_chars: i64, other_chars: i64) -> i64 {
    let cyr = cyrillic_chars.max(0) as f64 / 2.5;
    let oth = other_chars.max(0) as f64 / 4.0;
    (cyr + oth).round() as i64
}

pub fn normalize_code_lang(raw: &str) -> String {
    let token = raw
        .trim()
        .split(|c: char| c.is_whitespace() || c == '{' || c == ',' || c == ';')
        .next()
        .unwrap_or("")
        .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '+' && c != '#' && c != '-' && c != '_')
        .to_ascii_lowercase();

    match token.as_str() {
        "" | "text" | "txt" | "plain" | "plaintext" | "none" | "output" => "plain".to_string(),
        "js" | "jsx" | "mjs" | "cjs" | "node" => "javascript".to_string(),
        "ts" | "tsx" | "mts" | "cts" => "typescript".to_string(),
        "py" | "py3" | "python3" => "python".to_string(),
        "rs" => "rust".to_string(),
        "sh" | "shell" | "zsh" | "fish" | "console" => "bash".to_string(),
        "ps" | "ps1" | "pwsh" => "powershell".to_string(),
        "yml" => "yaml".to_string(),
        "md" | "markdown" => "markdown".to_string(),
        "c++" | "cc" | "cxx" | "hpp" => "cpp".to_string(),
        "c#" | "cs" => "csharp".to_string(),
        "rb" => "ruby".to_string(),
        "kt" | "kts" => "kotlin".to_string(),
        "golang" => "go".to_string(),
        "htm" => "html".to_string(),
        "jsonc" | "json5" => "json".to_string(),
        "dockerfile" => "docker".to_string(),
        other => {
            if other.len() > 24 {
                other[..24].to_string()
            } else {
                other.to_string()
            }
        }
    }
}

/// Extracts fenced markdown code blocks (`` ```lang `` or `~~~lang`) as `(normalized_lang, char_len)`.
pub fn extract_code_blocks(markdown: &str) -> Vec<(String, i64)> {
    if !markdown.contains("```") && !markdown.contains("~~~") {
        return Vec::new();
    }
    let mut blocks = Vec::new();
    let mut in_fence: Option<(char, usize, String, i64)> = None;

    for line in markdown.lines() {
        let trimmed = line.trim_start();
        if let Some((fence_ch, fence_len, ref lang, ref mut chars)) = in_fence {
            let close_len = trimmed.chars().take_while(|&c| c == fence_ch).count();
            if close_len >= fence_len && trimmed[close_len..].trim().is_empty() {
                blocks.push((lang.clone(), *chars));
                in_fence = None;
            } else {
                *chars += line.chars().count() as i64 + 1;
            }
            continue;
        }

        if let Some(first @ ('`' | '~')) = trimmed.chars().next() {
            let open_len = trimmed.chars().take_while(|&c| c == first).count();
            if open_len >= 3 {
                let info = &trimmed[open_len..];
                if first == '`' && info.contains("```") {
                    continue;
                }
                let lang = normalize_code_lang(info);
                in_fence = Some((first, open_len, lang, 0));
                continue;
            }
        }

        // Also handle mid-line opening fences like `Hello ```rust\nfn main() {}\n````
        if let Some(pos) = line.find("```") {
            let info = &line[pos + 3..];
            if !info.contains("```") && !info.trim().is_empty() {
                let lang = normalize_code_lang(info);
                in_fence = Some(('`', 3, lang, 0));
            }
        }
    }

    if let Some((_, _, lang, chars)) = in_fence {
        blocks.push((lang, chars));
    }
    blocks
}

pub fn compute_median_i64(values: &mut [i64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_unstable();
    let mid = values.len() / 2;
    if values.len() % 2 == 1 {
        values[mid] as f64
    } else {
        (values[mid - 1] as f64 + values[mid] as f64) / 2.0
    }
}

pub fn compute_median_f64(values: &mut [f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mid = values.len() / 2;
    if values.len() % 2 == 1 {
        values[mid]
    } else {
        (values[mid - 1] + values[mid]) / 2.0
    }
}

/// Counts user prompt style markers in a single lowercase pass.
#[derive(Debug, Clone, Copy, Default)]
pub struct MsgStyleFlags {
    pub polite: bool,
    pub error_fix: bool,
    pub why_question: bool,
    pub brevity: bool,
    pub shout_caps: bool,
    pub has_code: bool,
}

pub fn analyze_user_style(text: &str, has_code_blocks: bool) -> MsgStyleFlags {
    let lower = text.to_lowercase();
    let polite = ["пожалуйста", "спасибо", "благодар", "please", "thanks", "thank you", "спс", "пж"]
        .iter()
        .any(|k| lower.contains(k));
    let error_fix = [
        "не работает", "ошибка", "баг", "исправь", "почини", "сломал", "падает", "упал",
        "error", "bug", "fix", "fail", "crash", "exception", "traceback",
    ]
    .iter()
    .any(|k| lower.contains(k));
    let why_question = ["почему", "зачем", "отчего", "из-за чего", "why "]
        .iter()
        .any(|k| lower.contains(k))
        || lower.starts_with("why?")
        || lower.contains(" why?");
    let brevity = [
        "короче", "проще", "кратко", "в двух словах", "без воды", "tldr", "tl;dr",
        "brief", "shorter", "concise",
    ]
    .iter()
    .any(|k| lower.contains(k));

    let mut upper_letters = 0usize;
    let mut total_letters = 0usize;
    let mut run_upper = 0usize;
    let mut has_upper_run = false;
    for ch in text.chars() {
        if ch.is_alphabetic() {
            total_letters += 1;
            if ch.is_uppercase() {
                upper_letters += 1;
                run_upper += 1;
                if run_upper >= 6 {
                    has_upper_run = true;
                }
            } else {
                run_upper = 0;
            }
        } else {
            run_upper = 0;
        }
    }
    let shout_caps = total_letters >= 12
        && (has_upper_run || (upper_letters as f64 / total_letters as f64) > 0.45);

    MsgStyleFlags {
        polite,
        error_fix,
        why_question,
        brevity,
        shout_caps,
        has_code: has_code_blocks,
    }
}

/// Detects LaTeX math blocks (`$$`, `\[`, `\(`) and markdown tables (`| --- |`).
pub fn detect_rich_markup(markdown: &str) -> (bool, bool) {
    let has_latex = markdown.contains("$$")
        || markdown.contains("\\[")
        || markdown.contains("\\begin{");
    let has_table = markdown.lines().any(|l| {
        let t = l.trim();
        t.starts_with('|') && t.ends_with('|') && t.contains("---")
    });
    (has_latex, has_table)
}

/// Extracts normalized keywords (>= 4 chars) from text, filtering common RU/EN stop words.
pub fn extract_keywords(text: &str, max_per_msg: usize) -> Vec<String> {
    const STOP: &[&str] = &[
        // RU
        "этот", "этой", "этих", "этого", "этому", "этим", "быть", "было", "были", "была", "будет",
        "будут", "чтобы", "чтоб", "если", "тогда", "когда", "только", "также", "очень", "просто",
        "нужно", "надо", "можно", "может", "могут", "который", "которая", "которое", "которые",
        "которых", "которого", "потому", "через", "после", "перед", "между", "около", "выше",
        "ниже", "здесь", "там", "куда", "откуда", "зачем", "почему", "такой", "такая", "такие",
        "такого", "таком", "свой", "своя", "свое", "свои", "своих", "меня", "тебя", "него", "нее",
        "тебе", "себя", "себе", "всем", "всех", "всего", "всегда", "никогда", "еще", "уже", "или",
        "либо", "даже", "хотя", "ведь", "есть", "буду", "будем", "хочу", "хотел", "сделать",
        "сделай", "напиши", "помоги", "покажи", "скажи", "давай", "нужен", "нужна", "нужны",
        "другой", "другие", "других", "более", "менее", "один", "одна", "одно", "одни", "каждый",
        "каждая", "много", "мало", "хорошо", "плохо", "сейчас", "теперь", "потом", "дальше",
        "вместе", "вместо", "вообще", "точно", "вроде", "кажется", "конечно", "привет", "спасибо",
        "пожалуйста", "работает", "будет", "будто", "этого", "это", "все", "как", "что", "для",
        "при", "про", "без", "под", "над", "вот", "так", "тут", "где", "кто", "чем", "нет",
        // EN
        "that", "this", "with", "from", "have", "will", "would", "could", "should", "what", "when",
        "where", "which", "while", "about", "after", "before", "their", "there", "these", "those",
        "them", "then", "than", "into", "just", "like", "make", "more", "most", "much", "only",
        "other", "over", "some", "such", "take", "very", "want", "well", "were", "your", "also",
        "been", "both", "does", "done", "each", "even", "here", "need", "please", "thanks", "true",
        "false", "null", "none", "return", "const", "function", "import", "export", "class", "void",
        "self", "async", "await", "using", "pub", "string", "number", "bool", "http", "https",
        "com", "org", "www",
    ];

    let mut out = Vec::new();
    let mut cur = String::new();
    let flush = |buf: &mut String, out: &mut Vec<String>| {
        if buf.chars().count() >= 4 {
            let norm: String = buf
                .chars()
                .map(|c| match c {
                    'ё' | 'Ё' => 'е',
                    other => other.to_lowercase().next().unwrap_or(other),
                })
                .collect();
            let all_digits = norm.chars().all(|c| c.is_ascii_digit());
            if !all_digits && !STOP.contains(&norm.as_str()) {
                out.push(norm);
            }
        }
        buf.clear();
    };

    for ch in text.chars() {
        if ch.is_alphabetic() || ch == '_' || ch == '-' {
            cur.push(ch);
        } else {
            flush(&mut cur, &mut out);
            if out.len() >= max_per_msg {
                break;
            }
        }
    }
    if out.len() < max_per_msg {
        flush(&mut cur, &mut out);
    }
    out.truncate(max_per_msg);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cyrillic_token_estimate_weights_russian_higher() {
        let (cyr, oth) = count_cyrillic_and_other("Привет мир");
        assert_eq!(cyr, 9);
        assert_eq!(oth, 1);
        let tok_ru = estimate_tokens_from_counts(1000, 0);
        let tok_en = estimate_tokens_from_counts(0, 1000);
        assert_eq!(tok_ru, 400);
        assert_eq!(tok_en, 250);
    }

    #[test]
    fn extracts_and_normalizes_code_blocks() {
        let md = "Intro\n```rs\nfn main() {}\n```\nMiddle\n```py\nprint(1)\n```\n";
        let blocks = extract_code_blocks(md);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].0, "rust");
        assert!(blocks[0].1 > 0);
        assert_eq!(blocks[1].0, "python");
        assert!(blocks[1].1 > 0);

        let inline_open = extract_code_blocks("Hello ```rust\nfn main() {}\n```");
        assert_eq!(inline_open.len(), 1);
        assert_eq!(inline_open[0].0, "rust");
    }

    #[test]
    fn detects_style_markers_rich_markup_and_keywords() {
        let f = analyze_user_style("Спасибо, пожалуйста! Ошибка, не работает, почему? СДЕЛАЙ КОРОЧЕ", false);
        assert!(f.polite && f.error_fix && f.why_question && f.brevity);

        let (latex, table) = detect_rich_markup("Formula $$x^2$$\n| A | B |\n| --- | --- |\n| 1 | 2 |");
        assert!(latex && table);

        let kw = extract_keywords("Архитектура Connectome использует SQLite и Rust, please fix this", 20);
        assert!(kw.contains(&"архитектура".to_string()));
        assert!(kw.contains(&"connectome".to_string()));
        assert!(kw.contains(&"sqlite".to_string()));
        assert!(!kw.contains(&"please".to_string()));
    }

    #[test]
    fn computes_medians_for_odd_and_even_slices() {
        assert_eq!(compute_median_i64(&mut []), 0.0);
        assert_eq!(compute_median_i64(&mut [10, 2, 6]), 6.0);
        assert_eq!(compute_median_i64(&mut [10, 2, 6, 4]), 5.0);
        assert!((compute_median_f64(&mut [1.0, 5.0, 2.0, 4.0]) - 3.0).abs() < 1e-9);
    }
}
