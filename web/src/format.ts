export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) {
    return "—";
  }
  if (bytes < 1024) {
    return `${bytes} B`;
  }
  const units = ["KiB", "MiB", "GiB", "TiB"];
  let value = bytes;
  let unit = "B";
  for (const next of units) {
    if (value < 1024) {
      break;
    }
    value /= 1024;
    unit = next;
  }
  return `${value >= 10 || unit === "B" ? value.toFixed(0) : value.toFixed(1)} ${unit}`;
}

export function formatDate(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) {
    return "—";
  }
  return new Intl.DateTimeFormat("zh-CN", {
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  }).format(date);
}


const MIME_LABELS: Record<string, string> = {
  "application/pdf": "PDF 文档",
  "application/msword": "Word 文档",
  "application/vnd.openxmlformats-officedocument.wordprocessingml.document": "Word 文档",
  "application/vnd.ms-excel": "Excel 表格",
  "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet": "Excel 表格",
  "application/vnd.ms-powerpoint": "PPT 演示文稿",
  "application/vnd.openxmlformats-officedocument.presentationml.presentation": "PPT 演示文稿",
  "application/zip": "压缩包",
  "application/x-rar-compressed": "压缩包",
  "application/x-7z-compressed": "压缩包",
  "application/x-tar": "压缩包",
  "application/gzip": "压缩包",
  "application/json": "JSON 数据",
  "application/xml": "XML 数据",
};

const EXTENSION_LABELS: Record<string, string> = {
  mp4: "视频",
  mov: "视频",
  mkv: "视频",
  webm: "视频",
  avi: "视频",
  m4v: "视频",
  flv: "视频",
  mp3: "音乐",
  wav: "音乐",
  flac: "音乐",
  aac: "音乐",
  m4a: "音乐",
  ogg: "音乐",
  opus: "音乐",
  pdf: "PDF 文档",
  doc: "Word 文档",
  docx: "Word 文档",
  xls: "Excel 表格",
  xlsx: "Excel 表格",
  ppt: "PPT 演示文稿",
  pptx: "PPT 演示文稿",
  png: "图片",
  jpg: "图片",
  jpeg: "图片",
  gif: "图片",
  webp: "图片",
  bmp: "图片",
  svg: "图片",
  heic: "图片",
  zip: "压缩包",
  rar: "压缩包",
  "7z": "压缩包",
  tar: "压缩包",
  gz: "压缩包",
  txt: "文本",
  md: "Markdown 文本",
  json: "JSON 数据",
  xml: "XML 数据",
  csv: "CSV 表格",
  log: "日志文本",
  html: "网页",
  htm: "网页",
};

/** Friendly type label for a file/folder entry, with MIME fallback by extension. */
export function describeEntryType(entry: {
  kind: string;
  name: string;
  contentType?: string | null;
}): string {
  if (entry.kind === "folder") {
    return "目录";
  }
  const contentType = entry.contentType?.trim().toLowerCase() ?? "";
  if (contentType) {
    if (MIME_LABELS[contentType]) {
      return MIME_LABELS[contentType];
    }
    if (contentType.startsWith("video/")) {
      return `视频（${contentType}）`;
    }
    if (contentType.startsWith("audio/")) {
      return `音乐（${contentType}）`;
    }
    if (contentType.startsWith("image/")) {
      return `图片（${contentType}）`;
    }
    if (contentType.startsWith("text/")) {
      return contentType === "text/markdown" ? "Markdown 文本" : "文本";
    }
    return `文件（${contentType}）`;
  }
  const extension = entry.name.includes(".")
    ? entry.name.split(".").pop()?.toLowerCase() ?? ""
    : "";
  if (extension && EXTENSION_LABELS[extension]) {
    return EXTENSION_LABELS[extension];
  }
  return "文件";
}
