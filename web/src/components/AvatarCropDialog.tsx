import * as Dialog from "@radix-ui/react-dialog";
import { X } from "lucide-react";
import {
  type PointerEvent as ReactPointerEvent,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";

interface AvatarCropDialogProps {
  file: File | null;
  pending?: boolean;
  error?: string | null;
  onClose: () => void;
  onConfirm: (input: { contentType: string; dataBase64: string }) => void;
}

const PREVIEW_SIZE = 240;
const OUTPUT_SIZE = 512;

function clampOffsets(
  offset: { x: number; y: number },
  image: HTMLImageElement,
  zoom: number,
): { x: number; y: number } {
  const baseScale = Math.max(PREVIEW_SIZE / image.naturalWidth, PREVIEW_SIZE / image.naturalHeight);
  const scaledWidth = image.naturalWidth * baseScale * zoom;
  const scaledHeight = image.naturalHeight * baseScale * zoom;
  const maxX = Math.max(0, (scaledWidth - PREVIEW_SIZE) / 2);
  const maxY = Math.max(0, (scaledHeight - PREVIEW_SIZE) / 2);
  return {
    x: Math.max(-maxX, Math.min(maxX, offset.x)),
    y: Math.max(-maxY, Math.min(maxY, offset.y)),
  };
}

function drawCrop(
  canvas: HTMLCanvasElement,
  image: HTMLImageElement,
  zoom: number,
  offset: { x: number; y: number },
  size: number,
) {
  canvas.width = size;
  canvas.height = size;
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  const ratio = size / PREVIEW_SIZE;
  const baseScale = Math.max(size / image.naturalWidth, size / image.naturalHeight);
  const drawWidth = image.naturalWidth * baseScale * zoom;
  const drawHeight = image.naturalHeight * baseScale * zoom;
  const drawX = (size - drawWidth) / 2 + offset.x * ratio;
  const drawY = (size - drawHeight) / 2 + offset.y * ratio;
  ctx.fillStyle = "#ffffff";
  ctx.fillRect(0, 0, size, size);
  ctx.drawImage(image, drawX, drawY, drawWidth, drawHeight);
}

export function AvatarCropDialog({
  file,
  pending = false,
  error,
  onClose,
  onConfirm,
}: AvatarCropDialogProps) {
  const previewRef = useRef<HTMLCanvasElement>(null);
  const dragRef = useRef<{ startX: number; startY: number; originX: number; originY: number } | null>(
    null,
  );
  const [image, setImage] = useState<HTMLImageElement | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [zoom, setZoom] = useState(1);
  const [offset, setOffset] = useState({ x: 0, y: 0 });

  const objectUrl = useMemo(() => (file ? URL.createObjectURL(file) : null), [file]);

  useEffect(() => {
    if (!file || !objectUrl) {
      setImage(null);
      return;
    }
    const loaded = new Image();
    loaded.onload = () => {
      setImage(loaded);
      setZoom(1);
      setOffset({ x: 0, y: 0 });
      setLoadError(null);
    };
    loaded.onerror = () => {
      setLoadError("无法读取图片，请选择 PNG、JPEG 或 WebP 图片");
      setImage(null);
    };
    loaded.src = objectUrl;
    return () => {
      loaded.onload = null;
      loaded.onerror = null;
    };
  }, [file, objectUrl]);

  useEffect(() => {
    return () => {
      if (objectUrl) URL.revokeObjectURL(objectUrl);
    };
  }, [objectUrl]);

  useEffect(() => {
    if (!image || !previewRef.current) return;
    drawCrop(previewRef.current, image, zoom, offset, PREVIEW_SIZE);
  }, [image, zoom, offset]);

  function updateOffset(next: { x: number; y: number }) {
    if (!image) return;
    setOffset(clampOffsets(next, image, zoom));
  }

  function handlePointerDown(event: ReactPointerEvent<HTMLCanvasElement>) {
    if (!image) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    dragRef.current = {
      startX: event.clientX,
      startY: event.clientY,
      originX: offset.x,
      originY: offset.y,
    };
  }

  function handlePointerMove(event: ReactPointerEvent<HTMLCanvasElement>) {
    const drag = dragRef.current;
    if (!drag) return;
    updateOffset({
      x: drag.originX + (event.clientX - drag.startX),
      y: drag.originY + (event.clientY - drag.startY),
    });
  }

  function handlePointerUp(event: ReactPointerEvent<HTMLCanvasElement>) {
    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId);
    }
    dragRef.current = null;
  }

  function handleConfirm() {
    if (!image) return;
    const canvas = document.createElement("canvas");
    drawCrop(canvas, image, zoom, offset, OUTPUT_SIZE);
    const dataUrl = canvas.toDataURL("image/jpeg", 0.9);
    const base64 = dataUrl.split(",")[1] ?? "";
    if (!base64) {
      setLoadError("生成头像图片失败");
      return;
    }
    onConfirm({ contentType: "image/jpeg", dataBase64: base64 });
  }

  const message = error ?? loadError;

  return (
    <Dialog.Root
      open={Boolean(file)}
      onOpenChange={(next) => {
        if (!next && !pending) onClose();
      }}
    >
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content className="dialog-content" aria-describedby={undefined}>
          <div className="dialog-head">
            <Dialog.Title>裁剪头像</Dialog.Title>
            <Dialog.Close asChild>
              <button className="icon-button" type="button" aria-label="关闭" disabled={pending}>
                <X size={18} />
              </button>
            </Dialog.Close>
          </div>
          <p className="dialog-description">
            拖动图片调整位置，使用滑块缩放；最终会以圆形显示并保存为 512×512 图片。
          </p>
          <div className="avatar-crop-stage">
            <canvas
              ref={previewRef}
              className="avatar-crop-canvas"
              width={PREVIEW_SIZE}
              height={PREVIEW_SIZE}
              aria-label="头像裁剪预览"
              onPointerDown={handlePointerDown}
              onPointerMove={handlePointerMove}
              onPointerUp={handlePointerUp}
              onPointerCancel={handlePointerUp}
            />
          </div>
          <label className="avatar-crop-zoom">
            <span>缩放</span>
            <input
              type="range"
              min={1}
              max={3}
              step={0.05}
              value={zoom}
              aria-label="头像缩放"
              disabled={!image || pending}
              onChange={(event) => {
                const nextZoom = Number(event.target.value);
                setZoom(nextZoom);
                if (image) setOffset((current) => clampOffsets(current, image, nextZoom));
              }}
            />
          </label>
          {file ? <p className="cell-muted">{file.name}</p> : null}
          {message ? (
            <p className="form-error" role="alert">
              {message}
            </p>
          ) : null}
          <div className="dialog-actions">
            <button
              className="button secondary"
              type="button"
              onClick={onClose}
              disabled={pending}
            >
              取消
            </button>
            <button
              className="button primary"
              type="button"
              onClick={handleConfirm}
              disabled={!image || pending}
            >
              {pending ? "上传中…" : "应用头像"}
            </button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
