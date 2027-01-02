import * as Dialog from "@radix-ui/react-dialog";
import { Check, Copy, Download, X } from "lucide-react";
import { QRCodeSVG } from "qrcode.react";
import { useRef, useState } from "react";

import { useToast } from "../app/ToastProvider";

interface QrCodeDialogProps {
  open: boolean;
  url: string;
  title: string;
  subtitle?: string;
  fileName?: string;
  onClose: () => void;
}

export function QrCodeDialog({
  open,
  url,
  title,
  subtitle,
  fileName = "qrcode.png",
  onClose,
}: QrCodeDialogProps) {
  const toast = useToast();
  const svgWrapRef = useRef<HTMLDivElement | null>(null);
  const [copied, setCopied] = useState(false);

  async function handleCopy() {
    try {
      await navigator.clipboard.writeText(url);
      setCopied(true);
      toast.notify("已复制链接", "success");
      window.setTimeout(() => setCopied(false), 1500);
    } catch {
      toast.notify("复制失败，请手动复制链接", "error");
    }
  }

  function handleDownloadPng() {
    try {
      const svg = svgWrapRef.current?.querySelector("svg");
      if (!svg) {
        throw new Error("missing svg");
      }
      const serializer = new XMLSerializer();
      const source = serializer.serializeToString(svg);
      const blob = new Blob([source], { type: "image/svg+xml;charset=utf-8" });
      const objectUrl = URL.createObjectURL(blob);
      const image = new Image();
      image.onload = () => {
        try {
          const canvas = document.createElement("canvas");
          const size = 480;
          const padding = 32;
          canvas.width = size;
          canvas.height = size;
          const ctx = canvas.getContext("2d");
          if (!ctx) {
            throw new Error("no canvas context");
          }
          ctx.fillStyle = "#ffffff";
          ctx.fillRect(0, 0, size, size);
          ctx.drawImage(image, padding, padding, size - padding * 2, size - padding * 2);
          const pngUrl = canvas.toDataURL("image/png");
          const anchor = document.createElement("a");
          anchor.href = pngUrl;
          anchor.download = fileName;
          anchor.click();
        } catch {
          toast.notify("导出二维码失败", "error");
        } finally {
          URL.revokeObjectURL(objectUrl);
        }
      };
      image.onerror = () => {
        URL.revokeObjectURL(objectUrl);
        toast.notify("导出二维码失败", "error");
      };
      image.src = objectUrl;
    } catch {
      toast.notify("导出二维码失败", "error");
    }
  }

  return (
    <Dialog.Root
      open={open}
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
    >
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content className="dialog-content qr-dialog-content" aria-describedby={undefined}>
          <div className="dialog-head">
            <Dialog.Title>{title}</Dialog.Title>
            <Dialog.Close asChild>
              <button className="icon-button" type="button" aria-label="关闭">
                <X size={18} />
              </button>
            </Dialog.Close>
          </div>
          {subtitle ? <p className="dialog-description">{subtitle}</p> : null}

          <div className="qr-dialog-body">
            <div className="qr-dialog-surface" ref={svgWrapRef}>
              <QRCodeSVG
                value={url}
                size={220}
                bgColor="#ffffff"
                fgColor="#111111"
                level="M"
              />
            </div>
            <code className="token-reveal qr-dialog-url" data-testid="qr-dialog-url">
              {url}
            </code>
          </div>

          <div className="dialog-actions">
            <button className="button secondary" type="button" onClick={() => void handleCopy()}>
              {copied ? <Check size={16} /> : <Copy size={16} />}
              {copied ? "已复制" : "复制链接"}
            </button>
            <button className="button secondary" type="button" onClick={handleDownloadPng}>
              <Download size={16} />
              下载 PNG
            </button>
            <Dialog.Close asChild>
              <button className="button primary" type="button">
                关闭
              </button>
            </Dialog.Close>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
