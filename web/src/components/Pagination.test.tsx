import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import { Pagination } from "./Pagination";

describe("Pagination", () => {
  it("uses 20/50/100/200 page sizes and reports the current range", () => {
    const onPageChange = vi.fn();
    const onPageSizeChange = vi.fn();
    render(
      <Pagination
        total={120}
        page={2}
        pageSize={50}
        onPageChange={onPageChange}
        onPageSizeChange={onPageSizeChange}
      />,
    );

    expect(screen.getByText("第 51-100 条，共 120 条")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "第 2 页" })).toHaveAttribute(
      "aria-current",
      "page",
    );
    const sizeSelect = screen.getByLabelText("每页数量");
    expect(Array.from((sizeSelect as HTMLSelectElement).options).map((option) => option.value)).toEqual([
      "20",
      "50",
      "100",
      "200",
    ]);

    fireEvent.click(screen.getByRole("button", { name: "下一页" }));
    expect(onPageChange).toHaveBeenCalledWith(3);
    fireEvent.change(sizeSelect, { target: { value: "200" } });
    expect(onPageSizeChange).toHaveBeenCalledWith(200);
  });

  it("disables navigation on boundary pages and supports compact mode", () => {
    const { container } = render(
      <Pagination
        compact
        total={10}
        page={1}
        pageSize={20}
        onPageChange={() => {}}
        onPageSizeChange={() => {}}
      />,
    );
    expect(screen.getByRole("button", { name: "上一页" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "下一页" })).toBeDisabled();
    expect(container.querySelector(".pagination.compact")).toBeInTheDocument();
  });
});
