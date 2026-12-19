import { useEffect, useMemo, useState } from "react";
import type React from "react";
import { Link, useNavigate } from "react-router-dom";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ArrowRight,
  ArrowUpFromLine,
  ChevronDown,
  KeyRound,
  Link2,
  Loader2,
  ServerCog,
  Upload,
} from "lucide-react";
import { toast } from "sonner";
import { api, ApiError, queryKeys } from "@/lib/api";
import type { CreateTaskInput } from "@/types";
import { cn, detectSource, formatBytes, parseHeadersJson } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import { Field, Input, Select, Textarea } from "@/components/ui/input";
import { Switch } from "@/components/ui/primitives";
import { Card } from "@/components/ui/card";
import { SourceBadge } from "@/components/StatusBadge";

interface HomeForm {
  url: string;
  s3_config_id: string;
  bucket: string;
  object_key: string;
  filename: string;
  user_agent: string;
  referer: string;
  cookie: string;
  auth_username: string;
  auth_password: string;
  mega_password: string;
  headers_text: string;
  allow_overwrite: boolean;
  paused: boolean;
}

const initialForm: HomeForm = {
  url: "",
  s3_config_id: "",
  bucket: "",
  object_key: "",
  filename: "",
  user_agent: "",
  referer: "",
  cookie: "",
  auth_username: "",
  auth_password: "",
  mega_password: "",
  headers_text: "",
  allow_overwrite: false,
  paused: false,
};

type InputMode = "link" | "file";

function errorMessage(error: unknown): string {
  return error instanceof ApiError ? error.message : "请求失败，请稍后再试";
}

export function HomePage() {
  const [form, setForm] = useState<HomeForm>(initialForm);
  const [mode, setMode] = useState<InputMode>("link");
  const [torrentFile, setTorrentFile] = useState<File | null>(null);
  const [advanced, setAdvanced] = useState(false);
  const navigate = useNavigate();
  const queryClient = useQueryClient();

  const { data: configs, isLoading: configsLoading } = useQuery({
    queryKey: queryKeys.s3Configs,
    queryFn: api.listS3Configs,
  });
  const { data: buckets } = useQuery({
    queryKey: queryKeys.buckets(form.s3_config_id),
    queryFn: () => api.listBuckets(form.s3_config_id || undefined),
    enabled: Boolean(form.s3_config_id),
    retry: false,
    staleTime: 60_000,
  });

  useEffect(() => {
    if (!form.s3_config_id && configs && configs.length > 0) {
      const first = configs[0];
      setForm((current) => ({
        ...current,
        s3_config_id: first.id,
        bucket: current.bucket || first.bucket,
      }));
    }
  }, [configs, form.s3_config_id]);

  const detected = useMemo(() => detectSource(form.url), [form.url]);
  const source = mode === "file" ? "torrent" : detected;
  const isTorrent = source === "torrent";

  const create = useMutation({
    mutationFn: api.createTask,
    onSuccess: (task) => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.tasks });
      void queryClient.invalidateQueries({ queryKey: queryKeys.system });
      toast.success("已创建传输任务", {
        description: `${task.filename} · ${task.bucket}`,
      });
      navigate(`/tasks/${task.id}`);
    },
    onError: (error) => {
      toast.error("创建任务失败", { description: errorMessage(error) });
    },
  });

  const createTorrent = useMutation({
    mutationFn: api.createTorrent,
    onSuccess: (task) => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.torrents });
      void queryClient.invalidateQueries({ queryKey: queryKeys.tasks });
      void queryClient.invalidateQueries({ queryKey: queryKeys.system });
      toast.success("已添加磁力任务", {
        description: `${task.filename} · ${task.bucket}`,
      });
      navigate(`/tasks/${task.id}`);
    },
    onError: (error) => {
      toast.error("添加磁力任务失败", { description: errorMessage(error) });
    },
  });

  const uploadTorrent = useMutation({
    mutationFn: api.uploadTorrent,
    onSuccess: (task) => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.torrents });
      void queryClient.invalidateQueries({ queryKey: queryKeys.tasks });
      void queryClient.invalidateQueries({ queryKey: queryKeys.system });
      toast.success("已添加种子任务", {
        description: `${task.filename} · ${task.bucket}`,
      });
      navigate(`/tasks/${task.id}`);
    },
    onError: (error) => {
      toast.error("上传种子文件失败", { description: errorMessage(error) });
    },
  });

  const update = <K extends keyof HomeForm>(key: K, value: HomeForm[K]) => {
    setForm((current) => ({ ...current, [key]: value }));
  };

  const pending = create.isPending || createTorrent.isPending || uploadTorrent.isPending;

  const submit = (event: React.FormEvent) => {
    event.preventDefault();
    if (!form.s3_config_id) {
      toast.error("请选择 S3 配置");
      return;
    }
    if (!form.bucket.trim()) {
      toast.error("请填写存储桶名称");
      return;
    }
    if (mode === "file") {
      if (!torrentFile) {
        toast.error("请选择 .torrent 种子文件");
        return;
      }
      uploadTorrent.mutate({
        torrent: torrentFile,
        s3_config_id: form.s3_config_id,
        bucket: form.bucket.trim(),
        object_key: form.object_key.trim() || undefined,
        filename: form.filename.trim() || undefined,
        allow_overwrite: form.allow_overwrite,
        paused: form.paused,
      });
      return;
    }
    const url = form.url.trim();
    if (!url) {
      toast.error("请先粘贴下载链接");
      return;
    }
    if (!detected) {
      toast.error("无法识别链接协议", {
        description: "支持 http(s)://、MEGA 分享链接或 magnet: 链接",
      });
      return;
    }
    if (detected === "torrent") {
      createTorrent.mutate({
        url,
        s3_config_id: form.s3_config_id,
        bucket: form.bucket.trim(),
        object_key: form.object_key.trim() || undefined,
        filename: form.filename.trim() || undefined,
        allow_overwrite: form.allow_overwrite,
        paused: form.paused,
      });
      return;
    }
    const input: CreateTaskInput = {
      url:
        detected === "mega" && form.mega_password
          ? `${url}#${form.mega_password}`
          : url,
      source_type: "auto",
      s3_config_id: form.s3_config_id,
      bucket: form.bucket.trim(),
      object_key: form.object_key.trim() || undefined,
      filename: form.filename.trim() || undefined,
      user_agent: form.user_agent.trim() || undefined,
      referer: form.referer.trim() || undefined,
      cookie: form.cookie.trim() || undefined,
      auth_username: form.auth_username.trim() || undefined,
      auth_password: form.auth_password || undefined,
      headers: parseHeadersJson(form.headers_text),
      allow_overwrite: form.allow_overwrite,
    };
    create.mutate(input);
  };

  const config = configs?.find((item) => item.id === form.s3_config_id);

  return (
    <div className="mx-auto w-full max-w-4xl animate-fade-up">
      <Card className="overflow-hidden">
        <div className="flex items-center gap-2.5 border-b border-slate-200 px-4 py-4 sm:px-6">
          <div className="grid h-8 w-8 place-items-center rounded-lg bg-cyan-50 text-cyan-700">
            <Link2 className="h-4 w-4" />
          </div>
          <h2 className="text-sm font-semibold text-slate-900">新建传输任务</h2>
        </div>

        <form onSubmit={submit} className="space-y-6 p-4 sm:p-6">
          <div className="inline-flex w-full gap-1 rounded-xl border border-slate-200 bg-slate-50 p-1 sm:w-auto">
            <button
              type="button"
              onClick={() => setMode("link")}
              className={cn(
                "inline-flex min-h-10 flex-1 items-center justify-center gap-1.5 rounded-lg px-3 py-2 text-xs font-medium transition-colors sm:min-h-0 sm:flex-none",
                mode === "link"
                  ? "bg-white text-slate-900 shadow-sm"
                  : "text-slate-500 hover:text-slate-700",
              )}
            >
              <Link2 className="h-3.5 w-3.5" />
              链接下载
            </button>
            <button
              type="button"
              onClick={() => setMode("file")}
              className={cn(
                "inline-flex min-h-10 flex-1 items-center justify-center gap-1.5 rounded-lg px-3 py-2 text-xs font-medium transition-colors sm:min-h-0 sm:flex-none",
                mode === "file"
                  ? "bg-white text-slate-900 shadow-sm"
                  : "text-slate-500 hover:text-slate-700",
              )}
            >
              <Upload className="h-3.5 w-3.5" />
              上传种子文件
            </button>
          </div>

          {mode === "link" ? (
            <Field label="下载链接">
              <div className="relative">
                <Link2 className="pointer-events-none absolute left-3.5 top-1/2 h-4 w-4 -translate-y-1/2 text-slate-500" />
                <Input
                  value={form.url}
                  onChange={(event) => update("url", event.target.value)}
                  placeholder="https://example.com/archive.zip、https://mega.nz/file/… 或 magnet:?xt=..."
                  className="h-12 pl-10 text-base sm:pr-24 sm:text-sm"
                  autoFocus
                  spellCheck={false}
                />
                <div className="pointer-events-none absolute right-2 top-1/2 hidden -translate-y-1/2 sm:block">
                  {detected ? (
                    <SourceBadge source={detected} />
                  ) : (
                    <span className="rounded-full border border-slate-200 px-2 py-1 text-[10px] text-slate-500">
                      {form.url.trim() ? "未识别协议" : "等待输入"}
                    </span>
                  )}
                </div>
              </div>
              {detected ? (
                <div className="mt-2 flex items-center gap-2 sm:hidden">
                  <SourceBadge source={detected} />
                  <span className="text-[11px] text-slate-500">已识别下载来源</span>
                </div>
              ) : form.url.trim() ? (
                <div className="mt-2 text-[11px] text-rose-600">
                  无法识别链接协议，支持 http(s)://、MEGA 分享链接或 magnet:
                </div>
              ) : null}
            </Field>
          ) : (
            <Field label="种子文件（.torrent，最大 10 MiB）">
              <div className="rounded-xl border border-dashed border-slate-300 bg-slate-50 p-3">
                <input
                  type="file"
                  accept=".torrent,application/x-bittorrent"
                  onChange={(event) => setTorrentFile(event.target.files?.[0] ?? null)}
                  className="block w-full text-xs text-slate-600 file:mr-3 file:min-h-10 file:rounded-lg file:border-0 file:bg-cyan-50 file:px-3 file:py-2 file:text-xs file:font-medium file:text-cyan-700 hover:file:bg-cyan-100"
                />
                {torrentFile ? (
                  <div className="mt-2 flex items-center justify-between gap-2 text-[11px] text-slate-500">
                    <span className="min-w-0 truncate font-mono">{torrentFile.name}</span>
                    <span className="shrink-0">{formatBytes(torrentFile.size)}</span>
                  </div>
                ) : (
                  <p className="mt-2 text-[11px] text-slate-500">
                    选择本地 .torrent 文件，添加后可选择要下载的文件。
                  </p>
                )}
              </div>
            </Field>
          )}

          {mode === "link" && detected === "mega" ? (
            <Field label="MEGA 分享密码">
              <Input
                type="password"
                value={form.mega_password}
                onChange={(event) => update("mega_password", event.target.value)}
                placeholder="有密码时填写"
                autoComplete="off"
              />
            </Field>
          ) : null}

          <div className="grid gap-4 sm:grid-cols-2">
            <Field label="S3 配置">
              <Select
                value={form.s3_config_id}
                onChange={(event) => {
                  const id = event.target.value;
                  const next = configs?.find((item) => item.id === id);
                  setForm((current) => ({
                    ...current,
                    s3_config_id: id,
                    bucket: next?.bucket || current.bucket,
                  }));
                }}
                disabled={configsLoading}
              >
                <option value="" disabled>
                  {configsLoading ? "加载中…" : "请选择配置"}
                </option>
                {configs?.map((item) => (
                  <option key={item.id} value={item.id}>
                    {item.name} {item.endpoint ? `· ${item.endpoint}` : "· AWS S3"}
                  </option>
                ))}
              </Select>
            </Field>
            <Field label="存储桶">
              <Input
                value={form.bucket}
                onChange={(event) => update("bucket", event.target.value)}
                placeholder={config?.bucket || "downloads"}
                list="bucket-options"
              />
              <datalist id="bucket-options">
                {buckets?.map((bucket) => (
                  <option key={bucket.name} value={bucket.name} />
                ))}
              </datalist>
            </Field>
          </div>

          {isTorrent ? (
            <div className="grid gap-3 sm:grid-cols-2">
              <div className="flex items-center justify-between gap-3 rounded-xl border border-slate-200 bg-slate-50 px-4 py-3">
                <div className="text-xs font-medium text-slate-800">添加后暂停</div>
                <Switch
                  checked={form.paused}
                  onCheckedChange={(value) => update("paused", value)}
                  label="添加后暂停"
                />
              </div>
              <div className="flex items-center justify-between gap-3 rounded-xl border border-amber-200 bg-amber-50 px-4 py-3">
                <div className="text-xs font-medium text-amber-800">允许覆盖已有对象</div>
                <Switch
                  checked={form.allow_overwrite}
                  onCheckedChange={(value) => update("allow_overwrite", value)}
                  label="允许覆盖"
                />
              </div>
            </div>
          ) : null}

          <button
            type="button"
            onClick={() => setAdvanced((value) => !value)}
            className="flex w-full items-center justify-between rounded-xl border border-slate-200 bg-slate-50 px-4 py-3 text-left transition-colors hover:bg-slate-100"
          >
            <span className="flex items-center gap-2 text-xs font-medium text-slate-700">
              <KeyRound className="h-3.5 w-3.5 text-slate-500" />
              高级选项
            </span>
            <ChevronDown
              className={cn(
                "h-4 w-4 text-slate-500 transition-transform",
                advanced && "rotate-180",
              )}
            />
          </button>

          {advanced ? (
            <div className="grid gap-4 rounded-2xl border border-slate-200 bg-slate-50 p-4 sm:grid-cols-2">
              <Field label="对象路径">
                <Input
                  value={form.object_key}
                  onChange={(event) => update("object_key", event.target.value)}
                  placeholder={
                    config?.default_prefix ? `${config.default_prefix}/` : "archive/file.zip"
                  }
                  spellCheck={false}
                />
              </Field>
              <Field label="自定义文件名">
                <Input
                  value={form.filename}
                  onChange={(event) => update("filename", event.target.value)}
                  placeholder="file.zip"
                  spellCheck={false}
                />
              </Field>
              {!isTorrent ? (
                <>
                  <Field label="User-Agent">
                    <Input
                      value={form.user_agent}
                      onChange={(event) => update("user_agent", event.target.value)}
                      placeholder="默认 FileUploader 客户端"
                    />
                  </Field>
                  <Field label="Referer">
                    <Input
                      value={form.referer}
                      onChange={(event) => update("referer", event.target.value)}
                      placeholder="https://example.com/"
                    />
                  </Field>
                  <Field label="Cookie">
                    <Input
                      value={form.cookie}
                      onChange={(event) => update("cookie", event.target.value)}
                      placeholder="session=…"
                    />
                  </Field>
                  <Field label="Basic Auth 用户名">
                    <Input
                      value={form.auth_username}
                      onChange={(event) => update("auth_username", event.target.value)}
                      placeholder="用户名"
                      autoComplete="off"
                    />
                  </Field>
                  <Field label="Basic Auth 密码">
                    <Input
                      type="password"
                      value={form.auth_password}
                      onChange={(event) => update("auth_password", event.target.value)}
                      placeholder="••••••••"
                      autoComplete="new-password"
                    />
                  </Field>
                  <Field label="自定义请求头">
                    <Textarea
                      value={form.headers_text}
                      onChange={(event) => update("headers_text", event.target.value)}
                      placeholder={"X-Api-Key: …\nAccept-Language: en-US"}
                      className="min-h-[96px] font-mono text-base sm:text-xs"
                      spellCheck={false}
                    />
                  </Field>
                  <div className="flex items-center justify-between gap-3 rounded-xl border border-amber-200 bg-amber-50 px-4 py-3 sm:col-span-2">
                    <div className="text-xs font-medium text-amber-800">允许覆盖已有对象</div>
                    <Switch
                      checked={form.allow_overwrite}
                      onCheckedChange={(value) => update("allow_overwrite", value)}
                      label="允许覆盖"
                    />
                  </div>
                </>
              ) : null}
            </div>
          ) : null}

          {configs && configs.length === 0 ? (
            <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-amber-200 bg-amber-50 px-4 py-3 text-xs text-amber-800">
              <span className="inline-flex items-center gap-2">
                <ServerCog className="h-4 w-4" />
                尚未配置 S3
              </span>
              <Link
                to="/settings"
                className="font-medium text-amber-700 underline-offset-4 hover:underline"
              >
                前往设置
              </Link>
            </div>
          ) : null}

          <div className="flex justify-end border-t border-slate-200 pt-5">
            <Button
              type="submit"
              size="lg"
              disabled={
                pending ||
                !configs?.length ||
                !form.s3_config_id ||
                !form.bucket.trim() ||
                (mode === "file" ? !torrentFile : !form.url.trim())
              }
              className="w-full sm:w-auto sm:min-w-[180px]"
            >
              {pending ? (
                <Loader2 className="h-4 w-4 animate-spin" />
              ) : (
                <ArrowUpFromLine className="h-4 w-4" />
              )}
              {pending
                ? "正在提交…"
                : mode === "file"
                  ? "上传种子任务"
                  : detected === "torrent"
                    ? "添加磁力任务"
                    : "开始传输"}
              {!pending ? <ArrowRight className="h-4 w-4" /> : null}
            </Button>
          </div>
        </form>
      </Card>
    </div>
  );
}
