import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { AvatarCropDialog } from "./AvatarCropDialog";

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("AvatarCropDialog", () => {
  it("exports a cropped square JPEG base64 payload", async () => {
    const originalImage = window.Image;
    vi.stubGlobal(
      "Image",
      class FakeImage {
        naturalWidth = 200;
        naturalHeight = 100;
        onload: (() => void) | null = null;
        onerror: (() => void) | null = null;
        set src(_value: string) {
          queueMicrotask(() => this.onload?.());
        }
      },
    );
    vi.stubGlobal("URL", {
      ...URL,
      createObjectURL: () => "blob:avatar",
      revokeObjectURL: () => {},
    });
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
      fillStyle: "",
      fillRect: vi.fn(),
      drawImage: vi.fn(),
    } as unknown as CanvasRenderingContext2D);
    vi.spyOn(HTMLCanvasElement.prototype, "toDataURL").mockReturnValue(
      "data:image/jpeg;base64,Zm9v",
    );

    const onConfirm = vi.fn();
    const file = new File(["avatar"], "avatar.png", { type: "image/png" });
    render(
      <AvatarCropDialog
        file={file}
        pending={false}
        error={null}
        onClose={() => {}}
        onConfirm={onConfirm}
      />,
    );

    expect(await screen.findByRole("dialog", { name: "裁剪头像" })).toBeInTheDocument();
    const apply = screen.getByRole("button", { name: "应用头像" });
    await waitFor(() => expect(apply).not.toBeDisabled());
    fireEvent.change(screen.getByLabelText("头像缩放"), { target: { value: "1.5" } });
    fireEvent.click(apply);
    expect(onConfirm).toHaveBeenCalledWith({
      contentType: "image/jpeg",
      dataBase64: "Zm9v",
    });
    expect(originalImage).toBeDefined();
  });
});
