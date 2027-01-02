// prism-react-renderer ile gelmeyen diller. Minus Windows'ta çalışır: PowerShell, TOML, INI gibi diller renksiz kalıyordu.
import { Prism } from "prism-react-renderer";

const L = Prism.languages;
const number = /\b0x[\da-f]+\b|\b\d+(?:\.\d+)?(?:[eE][+-]?\d+)?\w*\b/i;

const cFamily = (keywords, extra = {}) => ({
  comment: [{ pattern: /\/\*[\s\S]*?(?:\*\/|$)/, greedy: true }, { pattern: /\/\/.*/, greedy: true }],
  ...extra,
  string: { pattern: /@?"(?:\\[\s\S]|[^\\"\r\n])*"|'(?:\\.|[^\\'\r\n])*'/, greedy: true },
  annotation: { pattern: /(^|[^.])@[a-z]\w*/i, lookbehind: true, alias: "punctuation" },
  keyword: new RegExp(`\\b(?:${keywords})\\b`),
  boolean: /\b(?:true|false|null)\b/,
  "class-name": /\b[A-Z]\w*\b/,
  function: /\b[a-z_]\w*(?=\s*\()/i,
  number,
  operator: /[-+*/%=!<>&|^~?:]+/,
  punctuation: /[{}[\];(),.]/,
});

const COMMON = "abstract|as|base|break|case|catch|class|const|continue|default|do|else|enum|extends|final|finally|for|foreach|if|implements|import|in|instanceof|interface|is|new|override|package|private|protected|public|return|static|super|switch|this|throw|throws|try|using|void|while|yield|var";

const MORE = {
  powershell: {
    comment: [{ pattern: /<#[\s\S]*?(?:#>|$)/, greedy: true }, { pattern: /(^|[^`])#.*/, lookbehind: true, greedy: true }],
    string: [
      { pattern: /@"[\s\S]*?(?:\r?\n"@|$)|@'[\s\S]*?(?:\r?\n'@|$)/, greedy: true },
      { pattern: /"(?:`[\s\S]|""|[^`"])*"/, greedy: true, inside: { variable: /\$(?:\w+:)?\w+|\$\{[^}]+\}/ } },
      { pattern: /'(?:''|[^'])*'/, greedy: true },
    ],
    boolean: /\$(?:true|false|null)\b/i,
    variable: /\$(?:\w+:)?\w+|\$\{[^}]+\}/,
    function: [/\b[A-Z][a-z]+-[A-Z]\w+\b/, /(?<=^|[|;{(]\s*)(?:cd|ls|dir|cat|echo|rm|cp|mv|git|npm|npx|node|cargo|python|pip|dotnet|rustc|curl)\b/im],
    keyword: /\b(?:begin|break|catch|class|continue|do|else|elseif|end|exit|finally|for|foreach|function|if|in|param|process|return|switch|throw|trap|try|until|using|while)\b/i,
    parameter: { pattern: /(^|\s)-{1,2}[a-z][\w-]*/i, lookbehind: true, alias: "variable" },
    number,
    operator: /[|&<>=+*/%!]+/,
    punctuation: /[{}[\];(),.]/,
  },
  bash: {
    comment: { pattern: /(^|\s)#.*/, lookbehind: true, greedy: true },
    string: [{ pattern: /"(?:\\[\s\S]|[^\\"])*"/, greedy: true, inside: { variable: /\$\w+|\$\{[^}]+\}/ } }, { pattern: /'[^']*'/, greedy: true }],
    variable: /\$(?:\w+|[#?*!@$-])|\$\{[^}]+\}/,
    keyword: /\b(?:case|do|done|elif|else|esac|export|fi|for|function|if|in|local|return|then|until|while)\b/,
    function: /(?<=^|[|;&(]\s*)(?:sudo\s+)?[a-z][\w.-]*(?=\s|$)/m,
    parameter: { pattern: /(^|\s)-{1,2}[a-z][\w-]*/i, lookbehind: true, alias: "variable" },
    number,
    operator: /[|&<>=!]+/,
    punctuation: /[{}[\];()]/,
  },
  batch: {
    comment: { pattern: /^\s*(?:rem\b|::).*/im, greedy: true },
    string: { pattern: /"[^"\r\n]*"/, greedy: true },
    variable: /%%?[~:\w]+%?|![\w]+!/,
    keyword: /\b(?:call|do|else|endlocal|exit|for|goto|if|in|not|pause|set|setlocal|shift|start)\b/i,
    label: { pattern: /^\s*:\w+/m, alias: "function" },
    number,
    operator: /[|&<>=]+/,
  },
  toml: {
    comment: { pattern: /#.*/, greedy: true },
    table: { pattern: /^\s*\[\[?[^\]\r\n]+\]\]?/m, alias: "class-name" },
    property: /^[ \t]*[\w."'-]+(?=\s*=)/m,
    string: { pattern: /"""[\s\S]*?"""|'''[\s\S]*?'''|"(?:\\.|[^\\"\r\n])*"|'[^'\r\n]*'/, greedy: true },
    boolean: /\b(?:true|false)\b/,
    number,
    punctuation: /[=[\]{},.]/,
  },
  ini: {
    comment: { pattern: /^\s*[;#].*/m, greedy: true },
    table: { pattern: /^\s*\[[^\]\r\n]+\]/m, alias: "class-name" },
    property: /^[ \t]*[^=\r\n[;#]+(?=\s*=)/m,
    string: /"[^"\r\n]*"/,
    number,
    punctuation: /=/,
  },
  csharp: cFamily(`${COMMON}|async|await|bool|byte|char|decimal|delegate|double|event|explicit|extern|fixed|float|get|goto|implicit|int|internal|lock|long|namespace|object|operator|out|params|partial|readonly|record|ref|sealed|set|short|sizeof|stackalloc|string|struct|typeof|uint|ulong|unsafe|ushort|virtual|volatile|where`),
  java: cFamily(`${COMMON}|assert|boolean|byte|char|double|float|int|long|native|permits|record|sealed|short|strictfp|synchronized|transient|volatile`),
  php: cFamily(`${COMMON}|array|callable|echo|elseif|endif|endforeach|fn|function|global|match|namespace|readonly|require|require_once|include|include_once|trait|use`, { variable: /\$\w+/ }),
  docker: {
    comment: { pattern: /^\s*#.*/m, greedy: true },
    keyword: /^\s*(?:ADD|ARG|CMD|COPY|ENTRYPOINT|ENV|EXPOSE|FROM|HEALTHCHECK|LABEL|ONBUILD|RUN|SHELL|STOPSIGNAL|USER|VOLUME|WORKDIR)\b/im,
    string: { pattern: /"(?:\\[\s\S]|[^\\"])*"|'[^']*'/, greedy: true },
    variable: /\$\w+|\$\{[^}]+\}/,
    number,
  },
  ruby: {
    comment: { pattern: /#.*/, greedy: true },
    string: { pattern: /"(?:\\[\s\S]|[^\\"])*"|'(?:\\.|[^\\'])*'/, greedy: true },
    variable: /[@$]+\w+/,
    symbol: { pattern: /(^|[^:]):[a-z_]\w*/i, lookbehind: true },
    keyword: /\b(?:begin|break|case|class|def|do|else|elsif|end|ensure|for|if|in|module|next|nil|not|or|and|redo|require|rescue|retry|return|self|super|then|unless|until|when|while|yield)\b/,
    boolean: /\b(?:true|false)\b/,
    "class-name": /\b[A-Z]\w*\b/,
    number,
    punctuation: /[{}[\];(),.]/,
  },
  lua: {
    comment: { pattern: /--\[\[[\s\S]*?\]\]|--.*/, greedy: true },
    string: { pattern: /"(?:\\[\s\S]|[^\\"\r\n])*"|'(?:\\[\s\S]|[^\\'\r\n])*'|\[\[[\s\S]*?\]\]/, greedy: true },
    keyword: /\b(?:and|break|do|else|elseif|end|for|function|goto|if|in|local|nil|not|or|repeat|return|then|until|while)\b/,
    boolean: /\b(?:true|false)\b/,
    function: /\b[a-z_]\w*(?=\s*[({"'])/i,
    number,
    punctuation: /[{}[\];(),.:]/,
  },
  makefile: {
    comment: { pattern: /#.*/, greedy: true },
    target: { pattern: /^[^\s:=#][^:=#\r\n]*(?=:(?!=))/m, alias: "function" },
    variable: /\$[({][^)}]+[)}]|\$[@<^*]/,
    keyword: /^\s*(?:include|ifeq|ifneq|ifdef|ifndef|else|endif|define|endef|export)\b/m,
  },
};

for (const [name, grammar] of Object.entries(MORE)) if (!L[name]) L[name] = grammar;
for (const [alias, name] of Object.entries({ shell: "bash", sh: "bash", ps1: "powershell", bat: "batch", cs: "csharp", dockerfile: "docker", make: "makefile", rb: "ruby" })) {
  if (!L[alias]) L[alias] = L[name];
}
for (const [alias, name] of Object.entries({ scss: "css", less: "css", sass: "css", vue: "markup", rs: "rust" })) if (!L[alias]) L[alias] = L[name];
