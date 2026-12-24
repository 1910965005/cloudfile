const PREVIEWABLE_TYPES = new Set([
  "image/jpeg",
  "image/png",
  "image/webp",
  "image/gif",
]);

const PREVIEWABLE_EXTENSIONS = new Set(["jpg", "jpeg", "png", "webp", "gif"]);

export function isPreviewableImage(
  contentType: string | null | undefined,
  name: string,
): boolean {
  const normalized = (contentType ?? "").split(";")[0].trim().toLowerCase();
  if (PREVIEWABLE_TYPES.has(normalized)) {
    return true;
  }
  const extension = name.includes(".") ? name.split(".").pop()!.toLowerCase() : "";
  return PREVIEWABLE_EXTENSIONS.has(extension);
}
