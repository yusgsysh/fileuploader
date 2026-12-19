import { useEffect, useState } from "react";
import type React from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ArrowUpFromLine,
  FileWarning,
  Loader2,
  Magnet,
  Pause,
  Play,
  RefreshCw,
  RotateCcw,
  Trash2,
  Upload,
  Users,
  X,
  XCircle,
} from "lucide-react";
import { toast } from "sonner";
import { api, ApiError, queryKeys } from "@/lib/api";
import type { TorrentFile } from "@/types";
import { Button } from "@/components/ui/button";
import { Field, Input, Select } from "@/components/ui/input";
import { Badge, Switch } from "@/components/ui/primitives";
import { Card } from "@/components/ui/card";
import { StatusBadge, SourceBadge } from "@/components/StatusBadge";
import { TaskProgress } from "@/components/TaskProgress";
import {
  cn,
  formatBytes,
  formatSpeed,
  shortId,
  stageLabel,
  timeAgo,
} from "@/lib/utils";

interface TorrentForm {
  url: string;
  s3_config_id: string;
  bucket: string;
  object_key: string;
  filename: string;
  allow_overwrite: boolean;
  paused: boolean;
}

const initialForm: TorrentForm = {
  url: "",
  s3_config_id: "",
  bucket: "",
  object_key: "",
  filename: "",
  allow_overwrite: false,
  paused: false,
};

function errorMessage(error: unknown): string {
  return error instanceof ApiError ? error.message : "请求失败，请稍后再试";
}

export function TorrentsPage() {
  const [form, setForm] = useState<TorrentForm>(initialForm);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [mode, setMode] = useState<"magnet" | "file">("magnet");
  const [torrentFile, setTorrentFile] = useState<File | null>(null);
  const queryClient = useQueryClient();

  const { data: configs } = useQuery({
    queryKey: queryKeys.s3Configs,
    queryFn: api.listS3Configs,
  });
  const {
    data: torrents,
    isLoading,
    isFetching,
    refetch,
  } = useQuery({
    queryKey: queryKeys.torrents,
    queryFn: () => api.listTorrents(200),
    refetchInterval: 4000,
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

  const refreshAll = () => {
    void queryClient.invalidateQueries({ queryKey: queryKeys.torrents });
    void queryClient.invalidateQueries({ queryKey: queryKeys.tasks });
    void queryClient.invalidateQueries({ queryKey: queryKeys.system });
    if (selectedId) {
      void queryClient.invalidateQueries({ queryKey: queryKeys.torrent(selectedId) });
    }
  };

  const create = useMutation({
    mutationFn: api.createTorrent,
    onSuccess: (task) => {
      refreshAll();
      setForm((current) => ({
        ...initialForm,
        s3_config_id: current.s3_config_id,
        bucket: current.bucket,
      }));
      setSelectedId(task.id);
      toast.success("磁力任务已添加", { description: task.filename });
    },
    onError: (error) => toast.error("添加磁力任务失败", { description: errorMessage(error) }),
  });

  const createUpload = useMutation({
    mutationFn: api.uploadTorrent,
    onSuccess: (task) => {
      refreshAll();
      setForm((current) => ({
        ...initialForm,
        s3_config_id: current.s3_config_id,
        bucket: current.bucket,
      }));
      setTorrentFile(null);
      setSelectedId(task.id);
      toast.success("种子任务已添加", { description: task.filename });
    },
    onError: (error) => toast.error("上传种子文件失败", { description: errorMessage(error) }),
  });

  const action = useMutation({
    mutationFn: async ({
      kind,
      id,
    }: {
      kind: "pause" | "resume" | "cancel" | "retry" | "delete";
      id: string;
    }): Promise<unknown> => {
      if (kind === "pause") return api.pauseTorrent(id);
      if (kind === "resume") return api.resumeTorrent(id);
      if (kind === "cancel") return api.cancelTorrent(id);
      if (kind === "retry") return api.retryTask(id);
      await api.deleteTorrent(id);
    },
    onSuccess: (_value, { kind, id }) => {
      if (kind === "delete" && selectedId === id) setSelectedId(null);
      refreshAll();
      if (kind === "pause") toast.info("已暂停磁力任务");
      if (kind === "resume") toast.success("已恢复磁力任务");
      if (kind === "cancel") toast.info("已请求取消磁力任务");
      if (kind === "retry") toast.success("已重新加入队列");
      if (kind === "delete") toast.success("磁力任务已删除");
    },
    onError: (error) => toast.error("操作失败", { description: errorMessage(error) }),
  });

  const update = <K extends keyof TorrentForm>(key: K, value: TorrentForm[K]) => {
    setForm((current) => ({ ...current, [key]: value }));
  };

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
      createUpload.mutate({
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
    if (!form.url.trim()) {
      toast.error("请粘贴 Magnet URI");
      return;
    }
    create.mutate({
      url: form.url.trim(),
      s3_config_id: form.s3_config_id,
      bucket: form.bucket.trim(),
      object_key: form.object_key.trim() || undefined,
      filename: form.filename.trim() || undefined,
      allow_overwrite: form.allow_overwrite,
      paused: form.paused,
    });
  };

  const config = configs?.find((item) => item.id === form.s3_config_id);
  const busyId = action.isPending ? action.variables?.id : undefined;

  return (
    <div className="space-y-6 animate-fade-up">
      <div className="flex flex-col gap-4 sm:flex-row sm:items-end sm:justify-between">
        <div>
          <h1 className="text-2xl font-semibold tracking-tight text-slate-900 sm:text-3xl">
            磁力下载
          </h1>
          <p className="mt-1 text-xs text-slate-500">
            BitTorrent 下载完成后自动进入 S3 Multipart Upload 流程。
          </p>
        </div>
        <div className="flex items-center gap-2">
          <Button
            variant="outline"
            size="md"
            onClick={() => void refetch()}
            disabled={isFetching}
          >
            {isFetching ? (
              <Loader2 className="h-4 w-4 animate-spin" />
            ) : (
              <RefreshCw className="h-4 w-4" />
            )}
            刷新
          </Button>
        </div>
      </div>

      <Card className="overflow-hidden">
        <div className="flex items-center gap-2.5 border-b border-slate-200 px-4 py-4 sm:px-6">
          <div className="grid h-8 w-8 place-items-center rounded-lg bg-amber-50 text-amber-700">
            <Magnet className="h-4 w-4" />
          </div>
          <h2 className="text-sm font-semibold text-slate-900">添加磁力任务</h2>
        </div>
        <form onSubmit={submit} className="space-y-4 p-4 sm:p-6">
          <div className="inline-flex w-full gap-1 rounded-xl border border-slate-200 bg-slate-50 p-1 sm:w-auto">
            <button
              type="button"
              onClick={() => setMode("magnet")}
              className={cn(
                "inline-flex flex-1 items-center justify-center gap-1.5 rounded-lg px-3 py-2 text-xs font-medium transition-colors sm:flex-none",
                mode === "magnet"
                  ? "bg-white text-slate-900 shadow-sm"
                  : "text-slate-500 hover:text-slate-700",
              )}
            >
              <Magnet className="h-3.5 w-3.5" />
              Magnet URI
            </button>
            <button
              type="button"
              onClick={() => setMode("file")}
              className={cn(
                "inline-flex flex-1 items-center justify-center gap-1.5 rounded-lg px-3 py-2 text-xs font-medium transition-colors sm:flex-none",
                mode === "file"
                  ? "bg-white text-slate-900 shadow-sm"
                  : "text-slate-500 hover:text-slate-700",
              )}
            >
              <Upload className="h-3.5 w-3.5" />
              上传种子文件
            </button>
          </div>
          {mode === "magnet" ? (
            <Field label="Magnet URI">
              <Input
                value={form.url}
                onChange={(event) => update("url", event.target.value)}
                placeholder="magnet:?xt=urn:btih:..."
                spellCheck={false}
                className="font-mono text-base sm:text-xs"
                autoFocus
              />
            </Field>
          ) : (
            <Field label="种子文件（.torrent，最大 10 MiB）">
              <div className="rounded-xl border border-dashed border-slate-300 bg-slate-50 p-3">
                <input
                  type="file"
                  accept=".torrent,application/x-bittorrent"
                  onChange={(event) => setTorrentFile(event.target.files?.[0] ?? null)}
                  className="block w-full text-xs text-slate-600 file:mr-3 file:rounded-lg file:border-0 file:bg-cyan-50 file:px-3 file:py-2 file:text-xs file:font-medium file:text-cyan-700 hover:file:bg-cyan-100"
                />
                {torrentFile ? (
                  <div className="mt-2 flex items-center justify-between gap-2 text-[11px] text-slate-500">
                    <span className="min-w-0 truncate font-mono">{torrentFile.name}</span>
                    <span className="shrink-0">{formatBytes(torrentFile.size)}</span>
                  </div>
                ) : (
                  <p className="mt-2 text-[11px] text-slate-500">
                    选择本地 .torrent 文件，解析元数据后进入 S3 上传流程。
                  </p>
                )}
              </div>
            </Field>
          )}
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
              >
                <option value="" disabled>
                  请选择配置
                </option>
                {configs?.map((item) => (
                  <option key={item.id} value={item.id}>
                    {item.name}
                  </option>
                ))}
              </Select>
            </Field>
            <Field label="存储桶">
              <Input
                value={form.bucket}
                onChange={(event) => update("bucket", event.target.value)}
                placeholder={config?.bucket || "downloads"}
              />
            </Field>
            <Field label="对象路径（可选）">
              <Input
                value={form.object_key}
                onChange={(event) => update("object_key", event.target.value)}
                placeholder={config?.default_prefix ? `${config.default_prefix}/` : "torrents/"}
                spellCheck={false}
              />
            </Field>
            <Field label="自定义文件名（可选）">
              <Input
                value={form.filename}
                onChange={(event) => update("filename", event.target.value)}
                placeholder="file.zip"
                spellCheck={false}
              />
            </Field>
          </div>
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
          <div className="flex justify-end border-t border-slate-200 pt-4">
            <Button
              type="submit"
              size="lg"
              disabled={
                create.isPending ||
                createUpload.isPending ||
                !configs?.length ||
                !form.s3_config_id ||
                !form.bucket.trim() ||
                (mode === "file" ? !torrentFile : !form.url.trim())
              }
              className="w-full sm:w-auto sm:min-w-[180px]"
            >
              {create.isPending || createUpload.isPending ? (
                <Loader2 className="h-4 w-4 animate-spin" />
              ) : (
                <ArrowUpFromLine className="h-4 w-4" />
              )}
              {create.isPending || createUpload.isPending
                ? "正在添加…"
                : mode === "file"
                  ? "上传种子任务"
                  : "添加磁力任务"}
            </Button>
          </div>
        </form>
      </Card>

      {selectedId ? (
        <TorrentFilesPanel
          id={selectedId}
          onClose={() => setSelectedId(null)}
          onChanged={refreshAll}
        />
      ) : null}

      <div className="space-y-3">
        {isLoading ? (
          <div className="space-y-3">
            {Array.from({ length: 2 }).map((_, index) => (
              <div
                key={index}
                className="h-40 animate-pulse rounded-2xl border border-slate-200 bg-slate-50"
              />
            ))}
          </div>
        ) : !torrents?.length ? (
          <div className="grid place-items-center rounded-2xl border border-dashed border-slate-200 bg-slate-50/60 px-6 py-16 text-center">
            <div className="grid h-14 w-14 place-items-center rounded-2xl border border-slate-200 bg-white">
              <Magnet className="h-6 w-6 text-slate-500" />
            </div>
            <h2 className="mt-4 text-sm font-medium text-slate-800">暂无磁力任务</h2>
            <p className="mt-1 text-xs text-slate-500">提交一个 Magnet URI 开始下载。</p>
          </div>
        ) : (
          torrents.map((task) => {
            const active = task.status === "running" || task.status === "pending";
            const terminal = !active;
            const canRetry = task.status === "failed" || task.status === "cancelled";
            const progress = task.progress.torrent;
            const canPause =
              active && task.stage !== "uploading" && task.stage !== "finalizing";
            return (
              <div
                key={task.id}
                className={cn(
                  "rounded-2xl border border-slate-200 bg-card/65 p-4 sm:p-5",
                  selectedId === task.id && "border-amber-300",
                )}
              >
                <div className="flex flex-wrap items-start justify-between gap-3">
                  <div className="min-w-0 flex-1">
                    <button
                      type="button"
                      onClick={() => setSelectedId(task.id)}
                      className="max-w-full truncate text-left text-[15px] font-medium text-slate-900 hover:text-amber-700"
                    >
                      {task.torrent_name || task.filename}
                    </button>
                    <div className="mt-1 flex flex-wrap items-center gap-x-2.5 gap-y-1 text-[11px] text-slate-500">
                      <SourceBadge source="torrent" />
                      <Badge>{stageLabel[task.stage]}</Badge>
                      <span className="font-mono">{shortId(task.id)}</span>
                      {task.total_bytes ? <span>{formatBytes(task.total_bytes)}</span> : null}
                      {task.metadata_resolved ? (
                        <span>
                          已选 {task.selected_files} / {task.total_files} 个文件
                        </span>
                      ) : (
                        <span>正在获取元数据…</span>
                      )}
                      {task.info_hash ? (
                        <span className="font-mono">{task.info_hash.slice(0, 12)}…</span>
                      ) : null}
                      <span>{timeAgo(task.created_at)}</span>
                    </div>
                  </div>
                  <div className="flex items-center gap-2">
                    {task.paused ? <Badge tone="amber">已暂停</Badge> : null}
                    <StatusBadge status={task.status} />
                  </div>
                </div>

                <div className="mt-3 sm:mt-4">
                  <TaskProgress task={task} compact />
                </div>

                <div className="mt-3 flex flex-wrap items-center justify-between gap-2 border-t border-slate-200 pt-3 text-[11px] text-slate-500">
                  <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
                    <span className="inline-flex items-center gap-1">
                      <Users className="h-3.5 w-3.5" />
                      Peer {progress?.peers ?? 0}
                    </span>
                    <span>BT 下载 {formatSpeed(progress?.download_speed_bps ?? 0)}</span>
                    <span>BT 上传 {formatSpeed(progress?.upload_speed_bps ?? 0)}</span>
                    {progress && progress.share_ratio_target > 0 ? (
                      <span>
                        共享率 {progress.share_ratio.toFixed(2)} /{" "}
                        {progress.share_ratio_target.toFixed(2)}
                      </span>
                    ) : null}
                    {progress?.state ? <span>状态 {progress.state}</span> : null}
                  </div>
                  <div className="flex flex-wrap items-center justify-end gap-1">
                    {active && task.paused ? (
                      <Button
                        size="sm"
                        variant="ghost"
                        disabled={busyId === task.id}
                        onClick={() => action.mutate({ kind: "resume", id: task.id })}
                      >
                        <Play className="h-3.5 w-3.5" />
                        恢复
                      </Button>
                    ) : null}
                    {canPause && !task.paused ? (
                      <Button
                        size="sm"
                        variant="ghost"
                        disabled={busyId === task.id}
                        onClick={() => action.mutate({ kind: "pause", id: task.id })}
                      >
                        <Pause className="h-3.5 w-3.5" />
                        暂停
                      </Button>
                    ) : null}
                    {active ? (
                      <Button
                        size="sm"
                        variant="ghost"
                        disabled={busyId === task.id}
                        onClick={() => action.mutate({ kind: "cancel", id: task.id })}
                      >
                        <XCircle className="h-3.5 w-3.5" />
                        取消
                      </Button>
                    ) : null}
                    {canRetry ? (
                      <Button
                        size="sm"
                        variant="ghost"
                        disabled={busyId === task.id}
                        onClick={() => action.mutate({ kind: "retry", id: task.id })}
                      >
                        <RotateCcw className="h-3.5 w-3.5" />
                        重试
                      </Button>
                    ) : null}
                    {terminal ? (
                      <Button
                        size="sm"
                        variant="ghost"
                        disabled={busyId === task.id}
                        onClick={() => {
                          if (window.confirm("确定删除该磁力任务及其临时文件吗？")) {
                            action.mutate({ kind: "delete", id: task.id });
                          }
                        }}
                        className="text-slate-500 hover:text-rose-600"
                      >
                        <Trash2 className="h-3.5 w-3.5" />
                        删除
                      </Button>
                    ) : null}
                  </div>
                </div>
                {task.error ? (
                  <div className="mt-3 break-words rounded-lg border border-rose-200 bg-rose-50 px-3 py-2 text-[11px] leading-relaxed text-rose-700/90">
                    <span className="mr-1.5 font-medium text-rose-600">
                      {task.status === "cancelled" ? "已取消" : "错误"}：
                    </span>
                    {task.error}
                  </div>
                ) : null}
              </div>
            );
          })
        )}
      </div>
    </div>
  );
}

function TorrentFilesPanel({
  id,
  onClose,
  onChanged,
}: {
  id: string;
  onClose: () => void;
  onChanged: () => void;
}) {
  const queryClient = useQueryClient();
  const [draft, setDraft] = useState<number[]>([]);
  const { data: detail, isLoading } = useQuery({
    queryKey: queryKeys.torrent(id),
    queryFn: () => api.getTorrent(id),
    refetchInterval: 3000,
  });

  const metadataResolved = detail?.metadata_resolved ?? false;
  const fileCount = detail?.files.length ?? 0;
  useEffect(() => {
    if (!detail) return;
    setDraft(detail.files.filter((file) => file.selected).map((file) => file.index));
  }, [id, metadataResolved, fileCount]);

  const save = useMutation({
    mutationFn: () => api.updateTorrentFiles(id, draft),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.torrent(id) });
      onChanged();
      toast.success("文件选择已更新");
    },
    onError: (error) => toast.error("更新文件选择失败", { description: errorMessage(error) }),
  });

  const files: TorrentFile[] = detail?.files ?? [];
  const toggle = (index: number) => {
    setDraft((current) =>
      current.includes(index)
        ? current.filter((value) => value !== index)
        : [...current, index].sort((a, b) => a - b),
    );
  };
  const selectedSize = files
    .filter((file) => draft.includes(file.index))
    .reduce((sum, file) => sum + file.size, 0);
  const editable =
    detail &&
    detail.status !== "completed" &&
    detail.stage !== "uploading" &&
    detail.stage !== "finalizing" &&
    files.length > 0;

  return (
    <Card className="overflow-hidden">
      <div className="flex items-start justify-between gap-3 border-b border-slate-200 px-4 py-4 sm:px-6">
        <div className="min-w-0">
          <div className="flex flex-wrap items-center gap-2">
            <h2 className="truncate text-sm font-semibold text-slate-900">
              {detail?.torrent_name || detail?.filename || "磁力任务详情"}
            </h2>
            {detail ? <StatusBadge status={detail.status} /> : null}
            {detail ? <Badge>{stageLabel[detail.stage]}</Badge> : null}
            {detail?.paused ? <Badge tone="amber">已暂停</Badge> : null}
          </div>
          <div className="mt-1 flex flex-wrap gap-x-3 gap-y-1 text-[11px] text-slate-500">
            {detail?.info_hash ? (
              <span className="font-mono">InfoHash {detail.info_hash}</span>
            ) : null}
            {detail?.torrent_total_bytes ? (
              <span>总大小 {formatBytes(detail.torrent_total_bytes)}</span>
            ) : null}
            {detail?.progress.torrent ? (
              <>
                <span>Peer {detail.progress.torrent.peers}</span>
                <span>下载 {formatSpeed(detail.progress.torrent.download_speed_bps)}</span>
                <span>上传 {formatSpeed(detail.progress.torrent.upload_speed_bps)}</span>
                <span>共享率 {detail.progress.torrent.share_ratio.toFixed(2)}</span>
              </>
            ) : null}
          </div>
        </div>
        <Button size="sm" variant="ghost" onClick={onClose} aria-label="关闭详情">
          <X className="h-4 w-4" />
        </Button>
      </div>

      <div className="p-4 sm:p-6">
        {isLoading ? (
          <div className="flex items-center gap-2 text-xs text-slate-500">
            <Loader2 className="h-4 w-4 animate-spin" />
            加载元数据…
          </div>
        ) : !metadataResolved ? (
          <div className="flex items-center gap-2 text-xs text-slate-500">
            <Loader2 className="h-4 w-4 animate-spin" />
            正在从 Peer 获取 Torrent 元数据与文件列表…
          </div>
        ) : files.length === 0 ? (
          <div className="flex items-center gap-2 text-xs text-slate-500">
            <FileWarning className="h-4 w-4" />
            该 Torrent 没有可下载文件。
          </div>
        ) : (
          <div className="space-y-4">
            <div className="flex flex-wrap items-center justify-between gap-3 text-xs text-slate-600">
              <span>
                已选 {draft.length} / {files.length} 个文件 · {formatBytes(selectedSize)}
              </span>
              {editable ? (
                <div className="flex items-center gap-2">
                  <Button
                    size="sm"
                    variant="outline"
                    onClick={() => setDraft(files.map((file) => file.index))}
                  >
                    全选
                  </Button>
                  <Button size="sm" variant="outline" onClick={() => setDraft([])}>
                    全不选
                  </Button>
                  <Button
                    size="sm"
                    disabled={save.isPending || draft.length === 0}
                    onClick={() => save.mutate()}
                  >
                    {save.isPending ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : null}
                    保存选择
                  </Button>
                </div>
              ) : null}
            </div>
            <div className="max-h-[360px] divide-y divide-slate-100 overflow-auto rounded-xl border border-slate-200 bg-slate-50/50">
              {files.map((file) => {
                const checked = draft.includes(file.index);
                return (
                  <label
                    key={file.index}
                    className={cn(
                      "flex cursor-pointer items-center gap-3 px-3 py-2.5 text-xs",
                      !editable && "cursor-default",
                    )}
                  >
                    <input
                      type="checkbox"
                      checked={checked}
                      disabled={!editable}
                      onChange={() => toggle(file.index)}
                      className="h-4 w-4 accent-amber-600"
                    />
                    <span className="min-w-0 flex-1 break-all font-mono text-[11px] text-slate-700">
                      {file.path}
                    </span>
                    <span className="shrink-0 font-mono text-[11px] text-slate-500">
                      {formatBytes(file.size)}
                    </span>
                  </label>
                );
              })}
            </div>
          </div>
        )}
      </div>
    </Card>
  );
}
