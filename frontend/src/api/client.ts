import type {
  AiSettingsView,
  AiSuggestResponse,
  AuthStatus,
  CategoryItem,
  DocumentDetail,
  DocumentItem,
  DocumentListResponse,
  RagSource,
  SearchResponse,
  SessionInfo,
  TagItem,
  TestAiResponse,
  VaultStats,
} from "../types";

let onUnauthorizedHandler: (() => void) | null = null;

export function setUnauthorizedHandler(fn: () => void) {
  onUnauthorizedHandler = fn;
}

async function request<T>(url: string, init?: RequestInit): Promise<T> {
  const res = await fetch(url, {
    credentials: "same-origin",
    ...init,
    headers: {
      ...(init?.body && !(init.body instanceof FormData)
        ? { "Content-Type": "application/json" }
        : {}),
      ...(init?.headers ?? {}),
    },
  });

  if (res.status === 401 && !url.startsWith("/api/auth/")) {
    onUnauthorizedHandler?.();
  }

  if (!res.ok) {
    let msg = `请求失败 (${res.status})`;
    try {
      const data = (await res.json()) as { error?: string };
      if (data.error) msg = data.error;
    } catch {
      // ignore non-json error body
    }
    throw new Error(msg);
  }

  return (await res.json()) as T;
}

export const api = {
  // Auth
  authStatus: () => request<AuthStatus>("/api/auth/status"),
  setupPassword: (password: string, remember_me: boolean) =>
    request<AuthStatus>("/api/auth/setup", {
      method: "POST",
      body: JSON.stringify({ password, remember_me }),
    }),
  login: (password: string, remember_me: boolean) =>
    request<AuthStatus>("/api/auth/login", {
      method: "POST",
      body: JSON.stringify({ password, remember_me }),
    }),
  logout: () => request<{ ok: boolean }>("/api/auth/logout", { method: "POST" }),
  changePassword: (current_password: string, new_password: string) =>
    request<{ ok: boolean }>("/api/auth/password", {
      method: "PUT",
      body: JSON.stringify({ current_password, new_password }),
    }),
  listSessions: () => request<SessionInfo[]>("/api/auth/sessions"),
  revokeSession: (id: string) =>
    request<{ ok: boolean }>(`/api/auth/sessions/${id}`, { method: "DELETE" }),

  // Categories
  listCategories: () => request<CategoryItem[]>("/api/categories"),
  createCategory: (payload: { name: string; parent_id?: string | null; color?: string }) =>
    request<CategoryItem>("/api/categories", {
      method: "POST",
      body: JSON.stringify(payload),
    }),
  updateCategory: (
    id: string,
    payload: { name?: string; parent_id?: string | null; color?: string; sort_order?: number },
  ) =>
    request<CategoryItem>(`/api/categories/${id}`, {
      method: "PATCH",
      body: JSON.stringify(payload),
    }),
  deleteCategory: (id: string) =>
    request<{ ok: boolean }>(`/api/categories/${id}`, { method: "DELETE" }),
  autoClassifyUncategorized: () =>
    request<{ ok: boolean; classified: number }>("/api/categories/auto-classify-uncategorized", {
      method: "POST",
    }),

  // Tags
  listTags: () => request<TagItem[]>("/api/tags"),
  createTag: (name: string, color?: string) =>
    request<TagItem>("/api/tags", {
      method: "POST",
      body: JSON.stringify({ name, color }),
    }),
  deleteTag: (id: string) =>
    request<{ ok: boolean }>(`/api/tags/${id}`, { method: "DELETE" }),

  // Documents
  listDocuments: (params: {
    category_id?: string | null;
    uncategorized?: boolean;
    tag_id?: string | null;
    file_kind?: string;
    index_status?: string;
    sort?: string;
    page?: number;
    page_size?: number;
  }) => {
    const qs = new URLSearchParams();
    if (params.category_id) qs.set("category_id", params.category_id);
    if (params.uncategorized) qs.set("uncategorized", "true");
    if (params.tag_id) qs.set("tag_id", params.tag_id);
    if (params.file_kind && params.file_kind !== "all") qs.set("file_kind", params.file_kind);
    if (params.index_status && params.index_status !== "all")
      qs.set("index_status", params.index_status);
    if (params.sort) qs.set("sort", params.sort);
    if (params.page) qs.set("page", String(params.page));
    if (params.page_size) qs.set("page_size", String(params.page_size));
    return request<DocumentListResponse>(`/api/documents?${qs.toString()}`);
  },
  getDocument: (id: string) => request<DocumentDetail>(`/api/documents/${id}`),
  updateDocument: (
    id: string,
    payload: {
      title?: string;
      category_id?: string | null;
      description?: string;
      ai_summary?: string;
      tag_ids?: string[];
    },
  ) =>
    request<DocumentDetail>(`/api/documents/${id}`, {
      method: "PATCH",
      body: JSON.stringify(payload),
    }),
  deleteDocument: (id: string) =>
    request<{ ok: boolean }>(`/api/documents/${id}`, { method: "DELETE" }),
  reindexDocument: (id: string) =>
    request<{ ok: boolean }>(`/api/documents/${id}/reindex`, { method: "POST" }),

  // Search & AI
  search: (params: {
    q: string;
    mode: "hybrid" | "keyword" | "semantic";
    category_id?: string | null;
    uncategorized?: boolean;
    tag_id?: string | null;
    file_kind?: string;
    page?: number;
    page_size?: number;
  }) => {
    const qs = new URLSearchParams({ q: params.q, mode: params.mode });
    if (params.category_id) qs.set("category_id", params.category_id);
    if (params.uncategorized) qs.set("uncategorized", "true");
    if (params.tag_id) qs.set("tag_id", params.tag_id);
    if (params.file_kind && params.file_kind !== "all") qs.set("file_kind", params.file_kind);
    if (params.page) qs.set("page", String(params.page));
    if (params.page_size) qs.set("page_size", String(params.page_size));
    return request<SearchResponse>(`/api/search?${qs.toString()}`);
  },
  aiSuggest: (docId: string) =>
    request<AiSuggestResponse>(`/api/ai/suggest/${docId}`, { method: "POST" }),

  // Settings & Stats
  getAiSettings: () => request<AiSettingsView>("/api/settings/ai"),
  updateAiSettings: (payload: {
    base_url: string;
    api_key?: string;
    chat_model: string;
    embedding_model: string;
    vision_model: string;
    enable_vision: boolean;
    enable_auto_summary: boolean;
  }) =>
    request<AiSettingsView>("/api/settings/ai", {
      method: "PUT",
      body: JSON.stringify(payload),
    }),
  testAiSettings: (payload: {
    base_url?: string;
    api_key?: string;
    chat_model?: string;
    embedding_model?: string;
  }) =>
    request<TestAiResponse>("/api/settings/ai/test", {
      method: "POST",
      body: JSON.stringify(payload),
    }),
  getStats: () => request<VaultStats>("/api/stats"),
  reindexAll: () => request<{ ok: boolean; queued: number }>("/api/admin/reindex-all", { method: "POST" }),
};

export interface UploadHandle {
  promise: Promise<DocumentItem[]>;
  abort: () => void;
}

export function uploadFilesWithProgress(
  files: File[],
  options: { categoryId?: string | null; tagIds?: string[]; description?: string; autoClassify?: boolean },
  onProgress: (percent: number) => void,
): UploadHandle {
  const xhr = new XMLHttpRequest();
  const promise = new Promise<DocumentItem[]>((resolve, reject) => {
    const form = new FormData();
    if (options.categoryId) form.append("category_id", options.categoryId);
    if (options.autoClassify === false) form.append("auto_classify", "false");
    if (options.description) form.append("description", options.description);
    if (options.tagIds && options.tagIds.length > 0) {
      form.append("tag_ids", options.tagIds.join(","));
    }
    for (const file of files) {
      form.append("files", file);
    }

    xhr.open("POST", "/api/documents/upload");
    xhr.withCredentials = true;

    xhr.upload.onprogress = (ev) => {
      if (ev.lengthComputable) {
        onProgress(Math.round((ev.loaded / ev.total) * 100));
      }
    };

    xhr.onload = () => {
      if (xhr.status === 401) {
        onUnauthorizedHandler?.();
      }
      if (xhr.status >= 200 && xhr.status < 300) {
        try {
          resolve(JSON.parse(xhr.responseText) as DocumentItem[]);
        } catch {
          reject(new Error("解析上传响应失败"));
        }
      } else {
        let msg = `上传失败 (${xhr.status})`;
        try {
          const parsed = JSON.parse(xhr.responseText) as { error?: string };
          if (parsed.error) msg = parsed.error;
        } catch {
          // ignore
        }
        reject(new Error(msg));
      }
    };

    xhr.onerror = () => reject(new Error("网络连接中断，上传失败"));
    xhr.onabort = () => reject(new Error("已取消上传"));
    xhr.send(form);
  });

  return {
    promise,
    abort: () => xhr.abort(),
  };
}

export async function streamAiChat(
  payload: {
    question: string;
    category_id?: string | null;
    document_id?: string | null;
    history?: { role: "user" | "assistant"; content: string }[];
  },
  callbacks: {
    onSources: (sources: RagSource[]) => void;
    onDelta: (text: string) => void;
    onError: (msg: string) => void;
    onDone: () => void;
  },
  signal?: AbortSignal,
) {
  const res = await fetch("/api/ai/chat", {
    method: "POST",
    credentials: "same-origin",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(payload),
    signal,
  });

  if (res.status === 401) {
    onUnauthorizedHandler?.();
  }
  if (!res.ok) {
    let msg = `AI 问答请求失败 (${res.status})`;
    try {
      const data = (await res.json()) as { error?: string };
      if (data.error) msg = data.error;
    } catch {
      // ignore
    }
    callbacks.onError(msg);
    callbacks.onDone();
    return;
  }

  const reader = res.body?.getReader();
  if (!reader) {
    callbacks.onDone();
    return;
  }

  const decoder = new TextDecoder();
  let buffer = "";
  let currentEvent = "message";

  while (true) {
    const { done, value } = await reader.read();
    if (done) break;
    buffer += decoder.decode(value, { stream: true });

    const lines = buffer.split("\n");
    buffer = lines.pop() ?? "";

    for (const rawLine of lines) {
      const line = rawLine.trimEnd();
      if (line.startsWith("event:")) {
        currentEvent = line.slice(6).trim();
      } else if (line.startsWith("data:")) {
        const data = line.slice(5).trim();
        if (currentEvent === "sources") {
          try {
            callbacks.onSources(JSON.parse(data) as RagSource[]);
          } catch {
            // ignore
          }
        } else if (currentEvent === "delta") {
          try {
            const parsed = JSON.parse(data) as { text?: string };
            if (parsed.text) callbacks.onDelta(parsed.text);
          } catch {
            // ignore
          }
        } else if (currentEvent === "error") {
          callbacks.onError(data);
        } else if (currentEvent === "done") {
          callbacks.onDone();
        }
      } else if (line === "") {
        currentEvent = "message";
      }
    }
  }
  callbacks.onDone();
}
