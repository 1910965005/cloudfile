import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import { FavoriteToggle } from "./FavoriteToggle";

describe("FavoriteToggle", () => {
  it("exposes pressed state and calls onToggle", () => {
    const onToggle = vi.fn();
    const { rerender } = render(
      <FavoriteToggle favorite={false} onToggle={onToggle} label="report.txt" />,
    );
    const button = screen.getByRole("button", { name: "收藏 report.txt" });
    expect(button).toHaveAttribute("aria-pressed", "false");
    fireEvent.click(button);
    expect(onToggle).toHaveBeenCalledTimes(1);

    rerender(
      <FavoriteToggle favorite pending onToggle={onToggle} label="report.txt" showLabel />,
    );
    const pressed = screen.getByRole("button", { name: "取消收藏 report.txt" });
    expect(pressed).toHaveAttribute("aria-pressed", "true");
    expect(pressed).toHaveAttribute("aria-busy", "true");
    expect(pressed).toBeDisabled();
    expect(screen.getByText("已收藏")).toBeInTheDocument();
  });
});
