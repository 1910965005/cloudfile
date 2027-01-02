export type PreviewKind =
  | "image"
  | "video"
  | "audio"
  | "pdf"
  | "markdown"
  | "code"
  | "text"
  | "none";

export const MAX_TEXT_PREVIEW_BYTES = 1024 * 1024; // 1 MiB

const IMAGE_TYPES = new Set([
  "image/jpeg",
  "image/png",
  "image/webp",
  "image/gif",
]);
const IMAGE_EXTENSIONS = new Set(["jpg", "jpeg", "png", "webp", "gif"]);

const VIDEO_TYPES = new Set([
  "video/mp4",
  "video/webm",
  "video/ogg",
  "video/quicktime",
]);
const VIDEO_EXTENSIONS = new Set(["mp4", "webm", "ogv", "mov"]);

const AUDIO_TYPES = new Set([
  "audio/mpeg",
  "audio/mp4",
  "audio/ogg",
  "audio/wav",
  "audio/x-wav",
  "audio/webm",
  "audio/flac",
  "audio/aac",
  "audio/opus",
]);
const AUDIO_EXTENSIONS = new Set([
  "mp3",
  "m4a",
  "ogg",
  "wav",
  "flac",
  "aac",
  "opus",
]);

const MARKDOWN_TYPES = new Set(["text/markdown", "text/x-markdown"]);
const MARKDOWN_EXTENSIONS = new Set(["md", "markdown"]);

const CODE_TYPES = new Set([
  "application/json",
  "text/html",
  "image/svg+xml",
  "application/xml",
  "text/xml",
  "text/javascript",
  "application/javascript",
  "text/css",
  "text/x-yaml",
  "text/yaml",
  "application/x-yaml",
  "application/toml",
]);
const CODE_EXTENSIONS = new Set([
  "json",
  "yaml",
  "yml",
  "toml",
  "xml",
  "html",
  "htm",
  "svg",
  "css",
  "scss",
  "js",
  "mjs",
  "cjs",
  "jsx",
  "ts",
  "tsx",
  "rs",
  "py",
  "go",
  "sh",
  "bash",
  "zsh",
  "sql",
  "ini",
  "conf",
  "env",
  "dockerfile",
  "java",
  "c",
  "h",
  "cpp",
  "hpp",
  "rb",
  "php",
]);

const TEXT_TYPES = new Set(["text/plain", "text/csv"]);
const TEXT_EXTENSIONS = new Set(["txt", "log", "csv"]);

const LANGUAGE_LABELS: Record<string, string> = {
  html: "HTML (源码)",
  htm: "HTML (源码)",
  svg: "SVG (源码)",
  xml: "XML (源码)",
  md: "Markdown",
  markdown: "Markdown",
  json: "JSON",
  yaml: "YAML",
  yml: "YAML",
  toml: "TOML",
  css: "CSS",
  scss: "SCSS",
  js: "JavaScript",
  mjs: "JavaScript",
  cjs: "JavaScript",
  jsx: "JSX",
  ts: "TypeScript",
  tsx: "TSX",
  rs: "Rust",
  py: "Python",
  go: "Go",
  sh: "Shell",
  bash: "Shell",
  zsh: "Shell",
  sql: "SQL",
  ini: "INI",
  conf: "Config",
  env: "Env",
  dockerfile: "Dockerfile",
  java: "Java",
  c: "C",
  h: "C Header",
  cpp: "C++",
  hpp: "C++ Header",
  rb: "Ruby",
  php: "PHP",
  csv: "CSV",
  log: "日志",
  txt: "纯文本",
};

function normalizeMime(contentType: string | null | undefined): string {
  return (contentType ?? "").split(";")[0].trim().toLowerCase();
}

function fileExtension(name: string): string {
  const base = name.split(/[/\\]/).pop() ?? name;
  const lower = base.toLowerCase();
  if (lower === "dockerfile") {
    return "dockerfile";
  }
  const dot = lower.lastIndexOf(".");
  if (dot < 0 || dot === lower.length - 1) {
    return "";
  }
  return lower.slice(dot + 1);
}

export function isPreviewableImage(
  contentType: string | null | undefined,
  name: string,
): boolean {
  const ext = fileExtension(name);
  if (ext === "svg" || ext === "html" || ext === "htm" || ext === "xml") {
    return false;
  }
  const mime = normalizeMime(contentType);
  if (IMAGE_TYPES.has(mime)) {
    return true;
  }
  return IMAGE_EXTENSIONS.has(ext);
}

export function getPreviewKind(
  contentType: string | null | undefined,
  name: string,
): PreviewKind {
  const mime = normalizeMime(contentType);
  const ext = fileExtension(name);

  // Never render active markup (HTML/SVG/XML) as images or documents.
  if (
    ext === "html" ||
    ext === "htm" ||
    ext === "svg" ||
    ext === "xml" ||
    mime === "text/html" ||
    mime === "image/svg+xml" ||
    mime === "application/xml" ||
    mime === "text/xml"
  ) {
    return "code";
  }
  if (IMAGE_TYPES.has(mime) || IMAGE_EXTENSIONS.has(ext)) {
    return "image";
  }
  if (mime === "application/pdf" || ext === "pdf") {
    return "pdf";
  }
  if (VIDEO_TYPES.has(mime) || VIDEO_EXTENSIONS.has(ext)) {
    return "video";
  }
  if (AUDIO_TYPES.has(mime) || AUDIO_EXTENSIONS.has(ext)) {
    return "audio";
  }
  if (MARKDOWN_TYPES.has(mime) || MARKDOWN_EXTENSIONS.has(ext)) {
    return "markdown";
  }
  if (CODE_TYPES.has(mime) || CODE_EXTENSIONS.has(ext)) {
    return "code";
  }
  if (TEXT_TYPES.has(mime) || TEXT_EXTENSIONS.has(ext)) {
    return "text";
  }
  return "none";
}

export function isPreviewableFile(
  contentType: string | null | undefined,
  name: string,
): boolean {
  return getPreviewKind(contentType, name) !== "none";
}

export function getCodeLanguageLabel(
  name: string,
  contentType?: string | null,
): string {
  const ext = fileExtension(name);
  if (ext && LANGUAGE_LABELS[ext]) {
    return LANGUAGE_LABELS[ext];
  }
  const mime = normalizeMime(contentType);
  if (mime === "text/html") return "HTML (源码)";
  if (mime === "image/svg+xml") return "SVG (源码)";
  if (mime === "application/xml" || mime === "text/xml") return "XML (源码)";
  if (mime === "application/json") return "JSON";
  if (mime === "text/markdown" || mime === "text/x-markdown") return "Markdown";
  if (mime === "text/csv") return "CSV";
  if (mime === "text/css") return "CSS";
  if (mime === "text/javascript" || mime === "application/javascript") return "JavaScript";
  return "纯文本";
}

export function parseContentRangeTotal(headerValue: string | null): number | null {
  if (!headerValue) {
    return null;
  }
  const match = headerValue.trim().match(/^bytes\s+(?:\d+-\d+|\*)\/(\d+|\*)$/i);
  if (!match || match[1] === "*") {
    return null;
  }
  const parsed = Number.parseInt(match[1], 10);
  return Number.isFinite(parsed) && parsed >= 0 ? parsed : null;
}
