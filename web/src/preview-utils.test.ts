import { describe, expect, it } from "vitest";

import {
  getCodeLanguageLabel,
  getPreviewKind,
  isPreviewableFile,
  isPreviewableImage,
  parseContentRangeTotal,
} from "./preview-utils";

describe("preview-utils", () => {
  it("classifies supported formats and keeps active markup as code", () => {
    expect(getPreviewKind("image/png", "photo.png")).toBe("image");
    expect(getPreviewKind("video/mp4", "clip.mp4")).toBe("video");
    expect(getPreviewKind("audio/mpeg", "song.mp3")).toBe("audio");
    expect(getPreviewKind("application/pdf", "spec.pdf")).toBe("pdf");
    expect(getPreviewKind("text/markdown", "README.md")).toBe("markdown");
    expect(getPreviewKind("text/plain", "notes.txt")).toBe("text");
    expect(getPreviewKind("application/json", "config.json")).toBe("code");
    expect(getPreviewKind("application/octet-stream", "archive.zip")).toBe("none");

    // HTML/SVG/XML must NEVER be treated as previewable images.
    expect(getPreviewKind("text/html", "index.html")).toBe("code");
    expect(getPreviewKind("image/svg+xml", "icon.svg")).toBe("code");
    expect(isPreviewableImage("image/svg+xml", "icon.svg")).toBe(false);
    expect(isPreviewableImage("text/html", "page.html")).toBe(false);
    expect(isPreviewableImage("image/jpeg", "pic.jpg")).toBe(true);
    expect(isPreviewableFile("image/svg+xml", "icon.svg")).toBe(true);
    expect(isPreviewableFile("application/octet-stream", "archive.bin")).toBe(false);
  });

  it("parses Content-Range totals and language labels", () => {
    expect(parseContentRangeTotal("bytes 0-1048575/2500000")).toBe(2500000);
    expect(parseContentRangeTotal("bytes */0")).toBe(0);
    expect(parseContentRangeTotal("bytes 0-10/*")).toBeNull();
    expect(parseContentRangeTotal(null)).toBeNull();

    expect(getCodeLanguageLabel("index.html")).toBe("HTML (源码)");
    expect(getCodeLanguageLabel("logo.svg")).toBe("SVG (源码)");
    expect(getCodeLanguageLabel("main.rs")).toBe("Rust");
    expect(getCodeLanguageLabel("notes.txt")).toBe("纯文本");
  });
});
