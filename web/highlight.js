// Zero-dependency lightweight syntax highlighter for dark-neutral Antigravity code blocks
function esc(str) {
  return String(str)
    .replace(/&/g, "&")
    .replace(/</g, "<")
    .replace(/>/g, ">");
}

const KW_MAP = {
  rs: /^(?:fn|let|mut|pub|struct|enum|impl|trait|for|in|if|else|match|while|loop|return|use|mod|crate|super|self|Self|async|await|move|where|type|const|static|unsafe|ref|as|break|continue|true|false|Some|None|Ok|Err)$/,
  rust: /^(?:fn|let|mut|pub|struct|enum|impl|trait|for|in|if|else|match|while|loop|return|use|mod|crate|super|self|Self|async|await|move|where|type|const|static|unsafe|ref|as|break|continue|true|false|Some|None|Ok|Err)$/,
  js: /^(?:const|let|var|function|return|if|else|for|of|in|while|switch|case|break|continue|try|catch|finally|throw|new|class|extends|import|export|default|from|async|await|typeof|instanceof|true|false|null|undefined|this)$/,
  ts: /^(?:const|let|var|function|return|if|else|for|of|in|while|switch|case|break|continue|try|catch|finally|throw|new|class|extends|implements|interface|type|enum|import|export|default|from|async|await|typeof|instanceof|readonly|private|public|protected|true|false|null|undefined|this)$/,
  py: /^(?:def|class|return|if|elif|else|for|in|while|try|except|finally|raise|with|as|import|from|pass|break|continue|lambda|yield|async|await|True|False|None|and|or|not|is)$/,
  sql: /^(?:SELECT|FROM|WHERE|INSERT|INTO|VALUES|UPDATE|SET|DELETE|CREATE|TABLE|INDEX|IF|NOT|EXISTS|PRIMARY|KEY|FOREIGN|REFERENCES|ORDER|BY|GROUP|LIMIT|JOIN|LEFT|INNER|ON|AND|OR|AS|DESC|ASC|PRAGMA|VIRTUAL|USING|FTS5)$/i,
  sh: /^(?:if|then|else|fi|for|do|done|while|case|esac|in|function|export|local|return|echo|cd|git|cargo|npm|node|python|pwsh)$/,
};

export function highlightCode(code, lang = "") {
  const normLang = String(lang || "").toLowerCase().replace(/^language-/, "");
  const family =
    normLang === "javascript" || normLang === "mjs" || normLang === "jsx" ? "js"
    : normLang === "typescript" || normLang === "tsx" ? "ts"
    : normLang === "python" ? "py"
    : normLang === "bash" || normLang === "zsh" || normLang === "powershell" || normLang === "ps1" ? "sh"
    : normLang;

  if (family === "json") {
    return esc(code).replace(
      /("[^"]*")(\s*:)?|\b(true|false|null)\b|\b(-?\d+(?:\.\d+)?)\b/g,
      (m, str, colon, bool, num) => {
        if (str) return colon ? `<span class="tok-key">${str}</span>${colon}` : `<span class="tok-str">${str}</span>`;
        if (bool) return `<span class="tok-kw">${bool}</span>`;
        if (num) return `<span class="tok-num">${num}</span>`;
        return m;
      }
    );
  }

  const kwRe = KW_MAP[family];
  if (!kwRe) {
    return esc(code);
  }

  const tokenRe = /(\/\/[^\n]*|#[^\n]*|\/\*[\s\S]*?\*\/|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|`(?:\\.|[^`\\])*`|\b\d+(?:\.\d+)?\b|\b[A-Za-z_][A-Za-z0-9_]*\b)/g;
  let out = "";
  let last = 0;
  let match;
  while ((match = tokenRe.exec(code)) !== null) {
    if (match.index > last) {
      out += esc(code.slice(last, match.index));
    }
    const tok = match[0];
    if (tok.startsWith("//") || tok.startsWith("/*") || (family === "py" || family === "sh") && tok.startsWith("#")) {
      out += `<span class="tok-com">${esc(tok)}</span>`;
    } else if (tok.startsWith('"') || tok.startsWith("'") || tok.startsWith("`")) {
      out += `<span class="tok-str">${esc(tok)}</span>`;
    } else if (/^\d/.test(tok)) {
      out += `<span class="tok-num">${esc(tok)}</span>`;
    } else if (kwRe.test(tok)) {
      out += `<span class="tok-kw">${esc(tok)}</span>`;
    } else {
      out += esc(tok);
    }
    last = tokenRe.lastIndex;
  }
  if (last < code.length) {
    out += esc(code.slice(last));
  }
  return out;
}
