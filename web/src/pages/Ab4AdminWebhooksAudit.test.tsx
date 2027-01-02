import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import type {
  AuditEventDto,
  WebhookDeliveryDto,
  WebhookDto,
} from "../api/admin";
import {
  emptyResponse,
  installF4Fetch,
  jsonResponse,
  mockUser,
  renderAppAt,
  type MockRequest,
} from "../test/f4";

const adminUser = {
  ...mockUser,
  displayName: "Admin User",
  email: "admin@example.test",
  isPlatformAdmin: true,
};

function makeWebhook(overrides: Partial<WebhookDto> = {}): WebhookDto {
  return {
    id: "019b0000-0000-7000-8000-000000000701",
    name: "审计同步",
    url: "https://hooks.example.test/cloudfile",
    events: ["file.*", "share_link.created"],
    enabled: true,
    createdBy: adminUser.id,
    createdAt: "2026-01-01T00:00:00Z",
    updatedAt: "2026-01-01T00:00:00Z",
    ...overrides,
  };
}

function makeDelivery(overrides: Partial<WebhookDeliveryDto> = {}): WebhookDeliveryDto {
  return {
    id: "019b0000-0000-7000-8000-000000000751",
    webhookId: "019b0000-0000-7000-8000-000000000701",
    eventId: "019b0000-0000-7000-8000-000000000761",
    eventAction: "file.created",
    payload: { fileId: "f-1", name: "hello.txt" },
    status: "delivered",
    attempts: 1,
    lastStatusCode: 200,
    lastError: null,
    createdAt: "2026-01-02T00:00:00Z",
    updatedAt: "2026-01-02T00:00:01Z",
    deliveredAt: "2026-01-02T00:00:01Z",
    ...overrides,
  };
}

function makeAuditEvent(overrides: Partial<AuditEventDto> = {}): AuditEventDto {
  return {
    id: "019b0000-0000-7000-8000-000000000901",
    action: "file.created",
    actorUserId: adminUser.id,
    actorName: "Admin User",
    targetType: "file",
    targetId: "019b0000-0000-7000-8000-000000000401",
    metadata: { name: "budget.xlsx", sizeBytes: 4096 },
    createdAt: "2027-01-01T08:00:00Z",
    ...overrides,
  };
}

afterEach(() => {
  vi.unstubAllGlobals();
  window.localStorage.clear();
  window.history.replaceState({}, "", "/");
});

describe("AB-4 admin guards", () => {
  it("blocks non-admin users from /admin/webhooks and /admin/audit without fetching data", async () => {
    const calls = installF4Fetch();
    const { unmount } = renderAppAt("/admin/webhooks");
    expect(await screen.findByText("需要平台管理员权限")).toBeInTheDocument();
    expect(calls.some((call) => call.url.pathname === "/api/v1/webhooks")).toBe(false);
    unmount();

    renderAppAt("/admin/audit");
    expect(await screen.findByText("需要平台管理员权限")).toBeInTheDocument();
    expect(calls.some((call) => call.url.pathname === "/api/v1/admin/audit")).toBe(false);
  });
});

describe("AB-4 /admin/webhooks", () => {
  it("lists, creates with one-time secret reveal, inspects deliveries and deletes webhook", async () => {
    let hooks: WebhookDto[] = [makeWebhook()];
    const deliveries: WebhookDeliveryDto[] = [
      makeDelivery(),
      makeDelivery({
        id: "019b0000-0000-7000-8000-000000000752",
        eventAction: "share_link.created",
        status: "failed",
        attempts: 3,
        lastStatusCode: 502,
        lastError: "bad gateway",
        deliveredAt: null,
        payload: { shareId: "s-1" },
      }),
    ];

    const calls = installF4Fetch(({ method, url, body }: MockRequest) => {
      if (url.pathname === "/api/v1/auth/me") {
        return jsonResponse({
          user: adminUser,
          method: "api_token",
          sessionId: null,
          emergencyModeId: null,
        });
      }
      if (method === "GET" && url.pathname === "/api/v1/webhooks") {
        return jsonResponse(hooks);
      }
      if (method === "POST" && url.pathname === "/api/v1/webhooks") {
        const payload = body as { name: string; url: string; events?: string[] };
        const created = makeWebhook({
          id: "019b0000-0000-7000-8000-000000000702",
          name: payload.name,
          url: payload.url,
          events: payload.events ?? ["*"],
        });
        hooks = [created, ...hooks];
        return jsonResponse({ webhook: created, secret: "whsec_one_time_secret_123" }, 201);
      }
      if (
        method === "GET" &&
        url.pathname === "/api/v1/webhooks/019b0000-0000-7000-8000-000000000701/deliveries"
      ) {
        return jsonResponse(deliveries);
      }
      if (
        method === "DELETE" &&
        url.pathname === "/api/v1/webhooks/019b0000-0000-7000-8000-000000000701"
      ) {
        hooks = hooks.filter((item) => item.id !== "019b0000-0000-7000-8000-000000000701");
        return emptyResponse(204);
      }
      return undefined;
    });

    const writeText = vi.fn(() => Promise.resolve());
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText },
    });

    renderAppAt("/admin/webhooks");

    const table = (await screen.findByText("审计同步")).closest("table")!;
    expect(within(table).getByText("https://hooks.example.test/cloudfile")).toBeInTheDocument();
    expect(within(table).getByText("file.*")).toBeInTheDocument();
    expect(within(table).getByText("share_link.created")).toBeInTheDocument();

    // Create webhook
    fireEvent.click(screen.getByRole("button", { name: "新建 Webhook" }));
    const createDialog = await screen.findByRole("dialog", { name: "新建 Webhook" });
    fireEvent.change(within(createDialog).getByLabelText("Webhook 名称"), {
      target: { value: "告警转发" },
    });
    fireEvent.change(within(createDialog).getByLabelText("目标 URL"), {
      target: { value: "https://alert.example.test/hook" },
    });
    fireEvent.click(within(createDialog).getByLabelText("全部事件 (*)"));
    fireEvent.click(within(createDialog).getByLabelText("共享 (share.*)"));
    fireEvent.change(within(createDialog).getByLabelText("自定义订阅事件"), {
      target: { value: "quota.updated" },
    });
    fireEvent.click(within(createDialog).getByRole("button", { name: "创建 Webhook" }));

    const secretPanel = await screen.findByTestId("webhook-secret-reveal");
    expect(within(secretPanel).getByTestId("webhook-secret-value")).toHaveTextContent(
      "whsec_one_time_secret_123",
    );
    const createCall = calls.find((call) => call.method === "POST" && call.url.pathname === "/api/v1/webhooks")!;
    expect(createCall.body).toMatchObject({
      name: "告警转发",
      url: "https://alert.example.test/hook",
      events: ["share.*", "quota.updated"],
    });

    // Copy and dismiss one-time secret
    fireEvent.click(within(secretPanel).getByRole("button", { name: "复制 Secret" }));
    await waitFor(() => expect(writeText).toHaveBeenCalledWith("whsec_one_time_secret_123"));
    fireEvent.click(within(secretPanel).getByRole("button", { name: "我已保存，关闭" }));
    expect(screen.queryByTestId("webhook-secret-reveal")).not.toBeInTheDocument();

    // Inspect deliveries drawer
    fireEvent.click(screen.getByRole("button", { name: "查看投递记录 审计同步" }));
    const deliveryDialog = await screen.findByRole("dialog", { name: "投递记录：审计同步" });
    expect(await within(deliveryDialog).findByText("bad gateway")).toBeInTheDocument();
    expect(within(deliveryDialog).getByText("HTTP 502")).toBeInTheDocument();
    expect(within(deliveryDialog).getByText("尝试 3 次")).toBeInTheDocument();
    expect(within(deliveryDialog).getByText(/"name": "hello.txt"/)).toBeInTheDocument();
    fireEvent.click(within(deliveryDialog).getByRole("button", { name: "关闭" }));

    // Delete webhook with confirmation
    fireEvent.click(screen.getByRole("button", { name: "删除 Webhook 审计同步" }));
    const confirm = await screen.findByRole("dialog", { name: "删除 Webhook" });
    fireEvent.click(within(confirm).getByRole("button", { name: "确认删除" }));
    expect(await screen.findByText("Webhook 已删除")).toBeInTheDocument();
    expect(
      calls.some(
        (call) =>
          call.method === "DELETE" &&
          call.url.pathname === "/api/v1/webhooks/019b0000-0000-7000-8000-000000000701",
      ),
    ).toBe(true);
  });
});

describe("AB-4 /admin/audit", () => {
  it("loads paginated audit logs, expands metadata, filters, validates range, and updates export links", async () => {
    const calls = installF4Fetch(({ method, url }: MockRequest) => {
      if (url.pathname === "/api/v1/auth/me") {
        return jsonResponse({
          user: adminUser,
          method: "api_token",
          sessionId: null,
          emergencyModeId: null,
        });
      }
      if (method === "GET" && url.pathname === "/api/v1/admin/audit") {
        const offset = Number(url.searchParams.get("offset") ?? "0");
        const limit = Number(url.searchParams.get("limit") ?? "50");
        const action = url.searchParams.get("action");
        if (offset >= 50) {
          return jsonResponse({
            items: [
              makeAuditEvent({
                id: "019b0000-0000-7000-8000-000000000902",
                action: "share_link.revoked",
                metadata: { tokenPrefix: "tok_2" },
              }),
            ],
            total: 60,
            limit,
            offset,
          });
        }
        return jsonResponse({
          items: [
            makeAuditEvent({
              action: action ?? "file.created",
            }),
          ],
          total: action ? 1 : 60,
          limit,
          offset,
        });
      }
      return undefined;
    });

    renderAppAt("/admin/audit");

    const table = await screen.findByRole("table");
    expect(within(table).getByText("Admin User")).toBeInTheDocument();
    expect(within(table).getByText("file.created")).toBeInTheDocument();

    // Expand metadata JSON
    fireEvent.click(within(table).getByRole("button", { name: "展开元数据 file.created" }));
    expect(await within(table).findByText(/"name": "budget.xlsx"/)).toBeInTheDocument();

    // Paginate to page 2 (offset=50)
    fireEvent.click(screen.getByRole("button", { name: "下一页" }));
    await waitFor(() => {
      expect(within(screen.getByRole("table")).getByText("share_link.revoked")).toBeInTheDocument();
    });
    expect(
      calls.some(
        (call) =>
          call.url.pathname === "/api/v1/admin/audit" &&
          call.url.searchParams.get("offset") === "50" &&
          call.url.searchParams.get("limit") === "50",
      ),
    ).toBe(true);

    // Invalid date range shows alert
    fireEvent.change(screen.getByLabelText("开始时间"), {
      target: { value: "2027-02-01T00:00" },
    });
    fireEvent.change(screen.getByLabelText("结束时间"), {
      target: { value: "2027-01-01T00:00" },
    });
    fireEvent.click(screen.getByRole("button", { name: "筛选" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("开始时间不能晚于结束时间");

    // Valid filter updates query params and export URLs
    fireEvent.change(screen.getByLabelText("开始时间"), {
      target: { value: "2027-01-01T00:00" },
    });
    fireEvent.change(screen.getByLabelText("结束时间"), {
      target: { value: "2027-02-01T00:00" },
    });
    fireEvent.change(screen.getByLabelText("操作类型 Action"), {
      target: { value: "share_link.created" },
    });
    fireEvent.click(screen.getByRole("button", { name: "筛选" }));

    await waitFor(() => {
      expect(
        calls.some(
          (call) =>
            call.url.pathname === "/api/v1/admin/audit" &&
            call.url.searchParams.get("action") === "share_link.created" &&
            call.url.searchParams.get("offset") === "0",
        ),
      ).toBe(true);
    });

    const jsonExport = screen.getByRole("link", { name: "导出 JSON" });
    const csvExport = screen.getByRole("link", { name: "导出 CSV" });
    expect(jsonExport.getAttribute("href")).toContain("format=json");
    expect(jsonExport.getAttribute("href")).toContain("action=share_link.created");
    expect(csvExport.getAttribute("href")).toContain("format=csv");
    expect(csvExport.getAttribute("href")).toContain("action=share_link.created");
  });
});
