import type {
  AppSettings,
  AuthStatus,
  BucketInfo,
  CreateTaskInput,
  CreateTorrentInput,
  DownloadLink,
  DownloadMode,
  MegaStatus,
  MegaTestResult,
  S3Config,
  S3ConfigInput,
  S3TestResult,
  SystemStatus,
  Task,
  TaskDetail,
  TorrentDetail,
  UploadTorrentInput,
  TorrentFile,
  TorrentTask,
} from "@/types";

const API_BASE = "/api";

export class ApiError extends Error {
  code: string;
  status: number;

  constructor(message: string, code = "request_failed", status = 0) {
    super(message);
    this.name = "ApiError";
    this.code = code;
    this.status = status;
  }
}

function csrfToken(): string {
  const prefix = "XSRF-TOKEN=";
  const cookie = document.cookie
    .split("; ")
    .find((entry) => entry.startsWith(prefix));
  return cookie ? decodeURIComponent(cookie.slice(prefix.length)) : "";
}

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  const response = await fetch(`${API_BASE}${path}`, {
    ...init,
    credentials: "same-origin",
    headers: {
      Accept: "application/json",
      "Content-Type": "application/json",
      "X-XSRF-TOKEN": csrfToken(),
      ...(init?.headers ?? {}),
    },
  });
  if (!response.ok) {
    let message = `请求失败（${response.status}）`;
    let code = "request_failed";
    try {
      const body = await response.json();
      message = body?.error?.message ?? message;
      code = body?.error?.code ?? code;
    } catch {
      // Keep the status-based fallback.
    }
    if (response.status === 401 && !path.startsWith("/auth/")) {
      window.dispatchEvent(new Event("fu:unauthorized"));
    }
    throw new ApiError(message, code, response.status);
  }
  if (response.status === 204) {
    return undefined as T;
  }
  return (await response.json()) as T;
}

async function requestMultipart<T>(path: string, formData: FormData): Promise<T> {
  const response = await fetch(`${API_BASE}${path}`, {
    method: "POST",
    credentials: "same-origin",
    headers: {
      Accept: "application/json",
      "X-XSRF-TOKEN": csrfToken(),
    },
    body: formData,
  });
  if (!response.ok) {
    let message = `请求失败（${response.status}）`;
    let code = "request_failed";
    try {
      const body = await response.json();
      message = body?.error?.message ?? message;
      code = body?.error?.code ?? code;
    } catch {
      // Keep the status-based fallback.
    }
    if (response.status === 401 && !path.startsWith("/auth/")) {
      window.dispatchEvent(new Event("fu:unauthorized"));
    }
    throw new ApiError(message, code, response.status);
  }
  if (response.status === 204) {
    return undefined as T;
  }
  return (await response.json()) as T;
}

export const api = {
  authStatus: () => request<AuthStatus>("/auth/status"),
  login: (username: string, password: string) =>
    request<AuthStatus>("/auth/login", {
      method: "POST",
      body: JSON.stringify({ username, password }),
    }),
  setup: (username: string, password: string) =>
    request<AuthStatus>("/auth/setup", {
      method: "POST",
      body: JSON.stringify({ username, password }),
    }),
  logout: () => request<AuthStatus>("/auth/logout", { method: "POST" }),
  changePassword: (currentPassword: string, newPassword: string) =>
    request<AuthStatus>("/auth/password", {
      method: "POST",
      body: JSON.stringify({
        current_password: currentPassword,
        new_password: newPassword,
      }),
    }),

  listTasks: (limit = 200) => request<Task[]>(`/tasks?limit=${limit}`),
  getTask: (id: string) => request<TaskDetail>(`/tasks/${id}`),
  createTask: (input: CreateTaskInput) =>
    request<Task>("/tasks", { method: "POST", body: JSON.stringify(input) }),
  cancelTask: (id: string) =>
    request<Task>(`/tasks/${id}/cancel`, { method: "POST" }),
  retryTask: (id: string) =>
    request<Task>(`/tasks/${id}/retry`, { method: "POST" }),
  deleteTask: (id: string) =>
    request<void>(`/tasks/${id}`, { method: "DELETE" }),
  listTorrents: (limit = 200) => request<TorrentTask[]>(`/torrents?limit=${limit}`),
  getTorrent: (id: string) => request<TorrentDetail>(`/torrents/${id}`),
  createTorrent: (input: CreateTorrentInput) =>
    request<TorrentTask>("/torrents", {
      method: "POST",
      body: JSON.stringify(input),
    }),
  uploadTorrent: (input: UploadTorrentInput) => {
    const form = new FormData();
    form.append("torrent", input.torrent);
    if (input.s3_config_id) form.append("s3_config_id", input.s3_config_id);
    if (input.bucket) form.append("bucket", input.bucket);
    if (input.object_key) form.append("object_key", input.object_key);
    if (input.filename) form.append("filename", input.filename);
    form.append("allow_overwrite", String(Boolean(input.allow_overwrite)));
    form.append("paused", String(Boolean(input.paused)));
    return requestMultipart<TorrentTask>("/torrents/upload", form);
  },
  pauseTorrent: (id: string) =>
    request<TorrentTask>(`/torrents/${id}/pause`, { method: "POST" }),
  resumeTorrent: (id: string) =>
    request<TorrentTask>(`/torrents/${id}/resume`, { method: "POST" }),
  cancelTorrent: (id: string) =>
    request<TorrentTask>(`/torrents/${id}/cancel`, { method: "POST" }),
  deleteTorrent: (id: string) =>
    request<void>(`/torrents/${id}`, { method: "DELETE" }),
  getTorrentFiles: (id: string) =>
    request<TorrentFile[]>(`/torrents/${id}/files`),
  updateTorrentFiles: (id: string, files: number[]) =>
    request<TorrentFile[]>(`/torrents/${id}/files`, {
      method: "PUT",
      body: JSON.stringify({ files }),
    }),
  getDownloadLink: (id: string, mode: DownloadMode = "presign", expires = 3600) =>
    request<DownloadLink>(
      `/tasks/${id}/download?mode=${mode}&expires=${Math.max(60, expires)}`,
    ),

  getSettings: () => request<AppSettings>("/settings"),
  updateSettings: (settings: AppSettings) =>
    request<AppSettings>("/settings", {
      method: "PUT",
      body: JSON.stringify(settings),
    }),

  listS3Configs: () => request<S3Config[]>("/s3/configs"),
  createS3Config: (input: S3ConfigInput) =>
    request<S3Config>("/s3/configs", {
      method: "POST",
      body: JSON.stringify(input),
    }),
  updateS3Config: (id: string, input: S3ConfigInput) =>
    request<S3Config>(`/s3/configs/${id}`, {
      method: "PUT",
      body: JSON.stringify(input),
    }),
  deleteS3Config: (id: string) =>
    request<void>(`/s3/configs/${id}`, { method: "DELETE" }),
  listBuckets: (configId?: string) =>
    request<BucketInfo[]>(
      `/s3/buckets${configId ? `?config_id=${encodeURIComponent(configId)}` : ""}`,
    ),
  testS3: (body: { config_id?: string; config?: S3ConfigInput }) =>
    request<S3TestResult>("/s3/test", {
      method: "POST",
      body: JSON.stringify(body),
    }),

  systemStatus: () => request<SystemStatus>("/system/status"),
  megaStatus: () => request<MegaStatus>("/system/mega/status"),
  megaTest: (url?: string) =>
    request<MegaTestResult>("/system/mega/test", {
      method: "POST",
      body: JSON.stringify({ url: url || null }),
    }),
};

export const queryKeys = {
  auth: ["auth"] as const,
  tasks: ["tasks"] as const,
  task: (id: string) => ["task", id] as const,
  torrents: ["torrents"] as const,
  torrent: (id: string) => ["torrent", id] as const,
  settings: ["settings"] as const,
  s3Configs: ["s3-configs"] as const,
  system: ["system"] as const,
  buckets: (configId?: string) => ["buckets", configId ?? "default"] as const,
};
