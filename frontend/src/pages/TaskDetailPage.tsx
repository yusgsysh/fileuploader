import { useEffect, useMemo, useRef, useState } from "react";
import type React from "react";
import { Link, useNavigate, useParams } from "react-router-dom";
import { useQuery, useMutation, useQueryClient } from "@tanstack/react-query";
import {
  ArrowLeft,
  Check,
  Clipboard,
  Clock3,
  Cpu,
  Database,
  Download,
  DownloadCloud,
  FileText,
  FileWarning,
  HardDrive,
  History,
  Layers3,
  Loader2,
  Magnet,
  Pause,
  Play,
  RefreshCw,
  RotateCcw,
  Save,
  Server,
  Trash2,
  XCircle,
} from "lucide-react";
import { toast } from "sonner";
import { api, ApiError, queryKeys } from "@/lib/api";
import { useTaskActions } from "@/hooks/useTaskActions";
import type { DownloadLink, DownloadMode } from "@/types";
import { FileIcon } from "@/components/FileIcon";
import { StatusBadge, SourceBadge } from "@/components/StatusBadge";
import { TaskProgress } from "@/components/TaskProgress";
import { SpeedChart, type SpeedSample } from "@/components/SpeedChart";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/ui/primitives";
import {
  cn,
  formatBytes,
  formatDate,
  formatDuration,
  formatSpeed,
  hostnameOf,
  percentLabel,
  shortId,
  stageLabel,
  statusLabel,
} from "@/lib/utils";

export function TaskDetailPage() {
  const { id = "" } = useParams();
  const navigate = useNavigate();
  const actions = useTaskActions();
  const [samples, setSamples] = useState<SpeedSample[]>([]);
  const [expiry, setExpiry] = useState(3600);
  const [downloadLink, setDownloadLink] = useState<DownloadLink | null>(null);
  const [linkBusy, setLinkBusy] = useState<DownloadMode | null>(null);
  const [fileDraft, setFileDraft] = useState<number[]>([]);
  const signature = useRef("");
  const queryClient = useQueryClient();

  const { data: task, isLoading, error, refetch, isFetching } = useQuery({
    queryKey: queryKeys.task(id),
    queryFn: () => api.getTask(id),
    enabled: Boolean(id),
    refetchInterval: 5000,
  });

  const isTorrentTask = Boolean(
    task &&
      (task.source_type === "torrent" ||
        task.resolved_source === "torrent" ||
        task.progress.torrent),
  );

  const { data: torrentDetail } = useQuery({
    queryKey: queryKeys.torrent(id),
    queryFn: () => api.getTorrent(id),
    enabled: Boolean(id) && isTorrentTask,
    refetchInterval: 5000,
    retry: false,
  });
  const torrentFiles = torrentDetail?.files ?? [];

  const invalidate = () => {
    void queryClient.invalidateQueries({ queryKey: queryKeys.task(id) });
    void queryClient.invalidateQueries({ queryKey: queryKeys.tasks });
    void queryClient.invalidateQueries({ queryKey: queryKeys.torrents });
    void queryClient.invalidateQueries({ queryKey: queryKeys.torrent(id) });
    void queryClient.invalidateQueries({ queryKey: queryKeys.system });
  };

  const pauseTorrent = useMutation({
    mutationFn: () => api.pauseTorrent(id),
    onSuccess: () => {
      invalidate();
      toast.info("已暂停磁力任务");
    },
    onError: (error) =>
      toast.error("暂停失败", {
        description: error instanceof ApiError ? error.message : "请求失败，请稍后再试",
      }),
  });

  const resumeTorrent = useMutation({
    mutationFn: () => api.resumeTorrent(id),
    onSuccess: () => {
      invalidate();
      toast.success("已恢复磁力任务");
    },
    onError: (error) =>
      toast.error("恢复失败", {
        description: error instanceof ApiError ? error.message : "请求失败，请稍后再试",
      }),
  });

  const updateFiles = useMutation({
    mutationFn: () => api.updateTorrentFiles(id, fileDraft),
    onSuccess: () => {
      invalidate();
      toast.success("文件选择已更新");
    },
    onError: (error) =>
      toast.error("更新文件选择失败", {
        description: error instanceof ApiError ? error.message : "请求失败，请稍后再试",
      }),
  });

  useEffect(() => {
    setSamples([]);
    setDownloadLink(null);
    setFileDraft([]);
    signature.current = "";
  }, [id]);

  useEffect(() => {
    if (!torrentDetail) return;
    setFileDraft(
      torrentDetail.files.filter((file) => file.selected).map((file) => file.index),
    );
  }, [id, torrentDetail?.metadata_resolved, torrentDetail?.files.length]);

  useEffect(() => {
    if (!task) return;
    const torrent = task.progress.torrent;
    const sample = torrent
      ? {
          at: Date.now(),
          download: torrent.download_speed_bps,
          upload:
            task.stage === "uploading" || task.stage === "finalizing"
              ? task.progress.upload_speed_bps
              : 0,
          seed: torrent.upload_speed_bps,
        }
      : {
          at: Date.now(),
          download: task.progress.download_speed_bps,
          upload: task.progress.upload_speed_bps,
        };
    const nextSignature = [
      task.updated_at,
      task.downloaded_bytes,
      task.uploaded_bytes,
      Math.round(sample.download),
      Math.round(sample.upload),
      Math.round(sample.seed ?? 0),
      task.status,
    ].join(":");
    if (nextSignature === signature.current) return;
    signature.current = nextSignature;
    setSamples((current) => [...current, sample].slice(-120));
  }, [task]);

  const elapsed = useMemo(() => {
    if (!task?.started_at) return null;
    const start = new Date(task.started_at).getTime();
    const end = task.finished_at ? new Date(task.finished_at).getTime() : Date.now();
    if (Number.isNaN(start) || Number.isNaN(end)) return null;
    return Math.max(0, (end - start) / 1000);
  }, [task?.started_at, task?.finished_at]);

  if (isLoading) {
    return (
      <div className="space-y-4">
        <div className="h-10 w-36 animate-pulse rounded-lg bg-slate-100" />
        <div className="h-48 animate-pulse rounded-2xl border border-slate-200 bg-slate-50" />
        <div className="h-64 animate-pulse rounded-2xl border border-slate-200 bg-slate-50" />
      </div>
    );
  }

  if (error || !task) {
    return (
      <div className="grid place-items-center rounded-2xl border border-dashed border-slate-200 px-6 py-24 text-center">
        <FileWarning className="h-9 w-9 text-slate-600" />
        <h1 className="mt-4 text-lg font-medium text-slate-800">任务不存在</h1>
        <p className="mt-1 text-sm text-slate-500">
          {error instanceof Error ? error.message : "该任务可能已被删除。"}
        </p>
        <Link to="/tasks" className="mt-5">
          <Button variant="outline">
            <ArrowLeft className="h-4 w-4" />
            返回任务列表
          </Button>
        </Link>
      </div>
    );
  }

  const active = task.status === "running" || task.status === "pending";
  const canRetry = task.status === "failed" || task.status === "cancelled";
  const parts = task.progress.parts.slice(-200).reverse();
  const torrent = task.progress.torrent;
  const torrentPaused = torrent?.paused ?? torrentDetail?.paused ?? false;
  const canPauseTorrent =
    active &&
    isTorrentTask &&
    task.stage !== "uploading" &&
    task.stage !== "finalizing";
  const metadataResolved = torrentDetail?.metadata_resolved ?? torrent?.metadata_resolved ?? false;
  const editableFiles =
    torrentDetail !== undefined &&
    torrentDetail.status !== "completed" &&
    torrentDetail.stage !== "uploading" &&
    torrentDetail.stage !== "finalizing" &&
    torrentFiles.length > 0;
  const selectedFileSize = torrentFiles
    .filter((file) => fileDraft.includes(file.index))
    .reduce((sum, file) => sum + file.size, 0);
  const toggleFile = (index: number) => {
    setFileDraft((current) =>
      current.includes(index)
        ? current.filter((value) => value !== index)
        : [...current, index].sort((a, b) => a - b),
    );
  };
  const copy = async (value: string, label: string) => {
    try {
      await navigator.clipboard.writeText(value);
      toast.success(`${label} 已复制`);
    } catch {
      toast.error("当前环境无法访问剪贴板");
    }
  };

  const loadLink = async (mode: DownloadMode) => {
    setLinkBusy(mode);
    try {
      const link = await api.getDownloadLink(task.id, mode, expiry);
      setDownloadLink(link);
      return link;
    } catch (error) {
      toast.error("生成下载链接失败", {
        description: error instanceof Error ? error.message : "请求失败，请稍后再试",
      });
      return null;
    } finally {
      setLinkBusy(null);
    }
  };

  const startDownload = async () => {
    const link = await loadLink("presign");
    if (link) {
      // The presigned URL carries an attachment disposition, so this starts a
      // download instead of navigating away from the task page.
      window.location.assign(link.url);
    }
  };

  const copyLink = async (mode: DownloadMode) => {
    const link = await loadLink(mode);
    if (!link) return;
    await copy(
      link.url,
      link.mode === "public" ? "公开下载链接" : "临时下载链接",
    );
  };

  return (
    <div className="space-y-6 animate-fade-up">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <Link
          to="/tasks"
          className="-ml-1 inline-flex min-h-9 items-center gap-1.5 rounded-lg px-1 text-xs text-slate-500 transition-colors hover:text-slate-800"
        >
          <ArrowLeft className="h-3.5 w-3.5" />
          全部任务
        </Link>
        <div className="flex flex-wrap items-center justify-end gap-2">
          <Button
            variant="ghost"
            size="sm"
            onClick={() => void refetch()}
            disabled={isFetching}
            title="刷新"
          >
            {isFetching ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <RefreshCw className="h-3.5 w-3.5" />
            )}
            刷新
          </Button>
          {canPauseTorrent && torrentPaused ? (
            <Button
              size="sm"
              variant="subtle"
              disabled={pauseTorrent.isPending || resumeTorrent.isPending}
              onClick={() => resumeTorrent.mutate()}
            >
              {resumeTorrent.isPending ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <Play className="h-3.5 w-3.5" />
              )}
              恢复
            </Button>
          ) : null}
          {canPauseTorrent && !torrentPaused ? (
            <Button
              size="sm"
              variant="outline"
              disabled={pauseTorrent.isPending || resumeTorrent.isPending}
              onClick={() => pauseTorrent.mutate()}
            >
              {pauseTorrent.isPending ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <Pause className="h-3.5 w-3.5" />
              )}
              暂停
            </Button>
          ) : null}
          {active ? (
            <Button
              size="sm"
              variant="outline"
              disabled={actions.busyId === task.id}
              onClick={() => actions.cancel(task.id)}
            >
              <XCircle className="h-3.5 w-3.5" />
              取消
            </Button>
          ) : null}
          {canRetry ? (
            <Button
              size="sm"
              variant="subtle"
              disabled={actions.busyId === task.id}
              onClick={() => actions.retry(task.id)}
            >
              <RotateCcw className="h-3.5 w-3.5" />
              重试
            </Button>
          ) : null}
          {!active ? (
            <Button
              size="sm"
              variant="ghost"
              disabled={actions.busyId === task.id}
              onClick={() => actions.deleteTask(task.id, () => navigate("/tasks"))}
              className="text-slate-500 hover:text-rose-600"
              title="删除任务"
              aria-label="删除任务"
            >
              <Trash2 className="h-3.5 w-3.5" />
            </Button>
          ) : null}
        </div>
      </div>

      <section className="relative overflow-hidden rounded-2xl border border-slate-200 bg-card/70 p-4 shadow-panel sm:p-6">
        <div className="pointer-events-none absolute -right-10 -top-24 h-64 w-64 rounded-full bg-cyan-50 blur-3xl" />
        <div className="relative flex flex-col gap-4 sm:flex-row sm:items-start">
          <FileIcon
            name={task.filename}
            contentType={task.content_type}
            className="h-14 w-14 rounded-2xl"
          />
          <div className="min-w-0 flex-1">
            <div className="flex flex-wrap items-center gap-2">
              <StatusBadge status={task.status} />
              <SourceBadge source={task.resolved_source} />
              <Badge>{stageLabel[task.stage]}</Badge>
              {torrentPaused ? <Badge tone="amber">已暂停</Badge> : null}
              {task.range_supported ? <Badge tone="green">支持断点续传</Badge> : null}
              {task.attempt > 1 ? <Badge tone="amber">第 {task.attempt} 次尝试</Badge> : null}
            </div>
            <h1 className="mt-2 break-all text-xl font-semibold tracking-tight text-slate-900 sm:text-2xl">
              {task.filename}
            </h1>
            <div className="mt-2 flex flex-wrap items-center gap-x-4 gap-y-1 text-[11px] text-slate-500">
              <span className="inline-flex items-center gap-1 font-mono">
                <Cpu className="h-3 w-3" />
                {shortId(task.id)}
              </span>
              <span className="inline-flex items-center gap-1">
                <Clock3 className="h-3 w-3" />
                {formatDate(task.created_at)}
              </span>
              {task.total_bytes ? <span>{formatBytes(task.total_bytes)}</span> : <span>大小未知</span>}
              {elapsed !== null ? <span>耗时 {formatDuration(elapsed)}</span> : null}
            </div>
          </div>
          <div className="grid w-full shrink-0 grid-cols-3 gap-2 sm:w-auto sm:grid-cols-1">
            {isTorrentTask ? (
              <>
                <Metric
                  label="BT 下载"
                  value={formatSpeed(torrent?.download_speed_bps ?? task.progress.download_speed_bps)}
                />
                <Metric
                  label="做种上传"
                  value={formatSpeed(torrent?.upload_speed_bps ?? 0)}
                />
                <Metric
                  label="S3 上传"
                  value={percentLabel(task.progress.upload_progress)}
                />
              </>
            ) : (
              <>
                <Metric label="下载" value={formatSpeed(task.progress.download_speed_bps)} />
                <Metric label="上传" value={formatSpeed(task.progress.upload_speed_bps)} />
                <Metric
                  label="剩余"
                  value={
                    task.progress.eta_secs !== null && task.progress.eta_secs !== undefined
                      ? formatDuration(task.progress.eta_secs)
                      : "—"
                  }
                />
              </>
            )}
          </div>
        </div>
      </section>

      <div className="grid grid-cols-1 gap-5 xl:grid-cols-[minmax(0,1fr)_340px]">
        <div className="min-w-0 space-y-5">
          <section className="panel p-4 sm:p-6">
            <div className="mb-4 flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2 text-sm font-semibold text-slate-900">
                <Layers3 className="h-4 w-4 text-cyan-700" />
                传输进度
              </div>
              <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] text-slate-500">
                {isTorrentTask && torrent ? (
                  <>
                    <span>
                      共享率 {torrent.share_ratio.toFixed(2)}
                      {torrent.share_ratio_target > 0
                        ? ` / ${torrent.share_ratio_target.toFixed(2)}`
                        : ""}
                    </span>
                    <span>
                      S3 分片 {task.progress.parts_completed}
                      {task.progress.parts_total ? ` / ${task.progress.parts_total}` : ""}
                    </span>
                  </>
                ) : (
                  <>
                    <span>总进度 {percentLabel(task.progress.overall_progress)}</span>
                    <span>
                      分片 {task.progress.parts_completed}
                      {task.progress.parts_total ? ` / ${task.progress.parts_total}` : ""}
                    </span>
                  </>
                )}
              </div>
            </div>
            <TaskProgress task={task} />
            <div className="mt-5">
              <SpeedChart samples={samples} torrent={isTorrentTask} />
            </div>
          </section>

          {torrent ? (
            <section className="panel p-4 sm:p-6">
              <div className="mb-4 flex items-center gap-2 text-sm font-semibold text-slate-900">
                <Magnet className="h-4 w-4 text-amber-700" />
                BitTorrent 详情
              </div>
              <div className="grid gap-3 sm:grid-cols-2">
                <Info label="InfoHash" value={torrent.info_hash ?? "—"} mono />
                <Info label="状态" value={torrent.state} />
                <Info label="Peer 数量" value={String(torrent.peers)} />
                <Info label="做种 Peer" value={String(torrent.seeders)} />
                <Info
                  label="文件选择"
                  value={`${torrent.selected_files} / ${torrent.total_files}`}
                />
                <Info
                  label="BT 已下载"
                  value={`${formatBytes(torrent.downloaded_bytes)} / ${formatBytes(
                    torrent.selected_bytes || torrent.total_bytes,
                  )}`}
                />
                <Info
                  label="BT 下载速度"
                  value={formatSpeed(torrent.download_speed_bps)}
                />
                <Info
                  label="BT 做种上传"
                  value={formatBytes(torrent.uploaded_bytes)}
                />
                <Info
                  label="BT 做种上传速度"
                  value={formatSpeed(torrent.upload_speed_bps)}
                />
                <Info
                  label="共享率"
                  value={
                    torrent.share_ratio_target > 0
                      ? `${torrent.share_ratio.toFixed(2)} / ${torrent.share_ratio_target.toFixed(2)}`
                      : torrent.share_ratio.toFixed(2)
                  }
                />
                <Info
                  label="S3 已上传"
                  value={`${formatBytes(task.uploaded_bytes)}${
                    task.total_bytes ? ` / ${formatBytes(task.total_bytes)}` : ""
                  }`}
                />
                <Info
                  label="S3 上传进度"
                  value={percentLabel(task.progress.upload_progress)}
                />
                <Info
                  label="S3 上传速度"
                  value={formatSpeed(
                    task.stage === "uploading" ? task.progress.upload_speed_bps : 0,
                  )}
                />
              </div>
            </section>
          ) : null}

          {isTorrentTask ? (
            <section className="panel overflow-hidden">
              <div className="flex flex-wrap items-center justify-between gap-2 border-b border-slate-200 px-4 py-4 sm:px-5">
                <div className="flex items-center gap-2 text-sm font-semibold text-slate-900">
                  <FileText className="h-4 w-4 text-amber-700" />
                  种子文件
                </div>
                {metadataResolved && torrentFiles.length > 0 ? (
                  <span className="text-[11px] text-slate-500">
                    已选 {fileDraft.length} / {torrentFiles.length} 个文件 ·{" "}
                    {formatBytes(selectedFileSize)}
                  </span>
                ) : null}
              </div>
              <div className="p-4 sm:p-5">
                {!metadataResolved ? (
                  <div className="flex items-center gap-2 text-xs text-slate-500">
                    <Loader2 className="h-4 w-4 animate-spin" />
                    正在从 Peer 获取 Torrent 元数据与文件列表…
                  </div>
                ) : torrentFiles.length === 0 ? (
                  <div className="flex items-center gap-2 text-xs text-slate-500">
                    <FileWarning className="h-4 w-4" />
                    该 Torrent 没有可下载文件。
                  </div>
                ) : (
                  <div className="space-y-3">
                    {editableFiles ? (
                      <div className="flex flex-wrap items-center gap-2">
                        <Button
                          size="sm"
                          variant="outline"
                          onClick={() => setFileDraft(torrentFiles.map((file) => file.index))}
                        >
                          全选
                        </Button>
                        <Button
                          size="sm"
                          variant="outline"
                          onClick={() => setFileDraft([])}
                        >
                          全不选
                        </Button>
                        <Button
                          size="sm"
                          disabled={updateFiles.isPending || fileDraft.length === 0}
                          onClick={() => updateFiles.mutate()}
                        >
                          {updateFiles.isPending ? (
                            <Loader2 className="h-3.5 w-3.5 animate-spin" />
                          ) : (
                            <Save className="h-3.5 w-3.5" />
                          )}
                          保存选择
                        </Button>
                      </div>
                    ) : null}
                    <div className="max-h-[360px] divide-y divide-slate-100 overflow-auto rounded-xl border border-slate-200 bg-slate-50/50">
                      {torrentFiles.map((file) => {
                        const checked = fileDraft.includes(file.index);
                        return (
                          <label
                            key={file.index}
                            className={cn(
                              "flex cursor-pointer items-center gap-3 px-3 py-2.5 text-xs",
                              !editableFiles && "cursor-default",
                            )}
                          >
                            <input
                              type="checkbox"
                              checked={checked}
                              disabled={!editableFiles}
                              onChange={() => toggleFile(file.index)}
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
            </section>
          ) : null}

          {task.progress.mega ? (
            <section className="panel p-4 sm:p-6">
              <div className="mb-4 flex items-center gap-2 text-sm font-semibold text-slate-900">
                <HardDrive className="h-4 w-4 text-violet-700" />
                MEGA 下载
              </div>
              <div className="grid gap-3 sm:grid-cols-2">
                <Info label="进程状态" value={task.progress.mega.process_state} />
                <Info
                  label="mega-get 进度"
                  value={
                    task.progress.mega.percentage !== null &&
                    task.progress.mega.percentage !== undefined
                      ? `${task.progress.mega.percentage.toFixed(1)}%`
                      : "按文件大小估算"
                  }
                />
                <Info label="临时占用" value={formatBytes(task.progress.mega.temp_bytes)} />
                <Info
                  label="文件数"
                  value={`${task.progress.mega.files_done} / ${task.progress.mega.files_total || "—"}`}
                />
                <Info
                  label="当前文件"
                  value={task.progress.mega.current_file ?? "—"}
                  className="sm:col-span-2"
                />
                <Info
                  label="临时目录"
                  value={task.progress.mega.temp_dir ?? "—"}
                  mono
                  className="sm:col-span-2"
                />
              </div>
            </section>
          ) : null}

          <section className="panel overflow-hidden">
            <div className="flex flex-wrap items-center justify-between gap-2 border-b border-slate-200 px-4 py-4 sm:px-5">
              <div className="flex items-center gap-2 text-sm font-semibold text-slate-900">
                <Database className="h-4 w-4 text-emerald-700" />
                分片明细
              </div>
              <Badge tone="green">
                已上传 {task.progress.parts_completed}
                {task.progress.parts_total ? ` / ${task.progress.parts_total}` : ""}
              </Badge>
            </div>
            {parts.length === 0 ? (
              <div className="px-4 py-10 text-center text-xs text-slate-500 sm:px-5">
                {active
                  ? "S3 确认每个 UploadPart 后，分片会显示在这里。"
                  : "暂无分片信息。"}
              </div>
            ) : (
              <div className="max-h-[360px] overflow-auto overscroll-contain">
                <table className="w-full min-w-[520px] text-left text-[11px] sm:min-w-0">
                  <thead className="sticky top-0 bg-card/95 text-[10px] uppercase tracking-wider text-slate-500 backdrop-blur">
                    <tr>
                      <th className="px-5 py-2.5 font-medium">分片</th>
                      <th className="px-3 py-2.5 font-medium">大小</th>
                      <th className="px-3 py-2.5 font-medium">ETag</th>
                      <th className="px-5 py-2.5 text-right font-medium">状态</th>
                    </tr>
                  </thead>
                  <tbody>
                    {parts.map((part) => (
                      <tr key={part.part_number} className="border-t border-slate-200">
                        <td className="px-5 py-2.5 font-mono text-slate-700">
                          #{part.part_number}
                        </td>
                        <td className="px-3 py-2.5 font-mono text-slate-600">
                          {formatBytes(part.size)}
                        </td>
                        <td className="max-w-[220px] truncate px-3 py-2.5 font-mono text-slate-600">
                          {part.etag ?? "—"}
                        </td>
                        <td className="px-5 py-2.5 text-right">
                          <span className="inline-flex items-center gap-1 rounded-full bg-emerald-50 px-2 py-0.5 text-emerald-700">
                            <Check className="h-3 w-3" />
                            {part.status === "uploaded" ? "已上传" : part.status}
                          </span>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </section>

          {task.error ? (
            <section className="rounded-2xl border border-rose-200 bg-rose-50 p-4 sm:p-5">
              <div className="flex items-center gap-2 text-sm font-semibold text-rose-700">
                <FileWarning className="h-4 w-4" />
                错误日志
              </div>
              <pre className="code-scroll mt-3 max-h-52 overflow-auto whitespace-pre-wrap break-words rounded-xl border border-rose-100 bg-slate-50 p-3 font-mono text-[11px] leading-relaxed text-rose-800/80">
                {task.error}
              </pre>
            </section>
          ) : null}

          <section className="panel overflow-hidden">
            <div className="border-b border-slate-200 px-4 py-4 sm:px-5">
              <div className="flex items-center gap-2 text-sm font-semibold text-slate-900">
                <History className="h-4 w-4 text-slate-600" />
                执行历史
              </div>
            </div>
            {task.history.length === 0 ? (
              <div className="px-4 py-8 text-center text-xs text-slate-500 sm:px-5">
                任务开始运行后会记录执行历史。
              </div>
            ) : (
              <div className="divide-y divide-slate-100">
                {task.history.map((item) => (
                  <div
                    key={item.id}
                    className="flex flex-wrap items-center justify-between gap-3 px-4 py-3 text-xs sm:px-5"
                  >
                    <div className="flex items-center gap-3">
                      <span className="font-mono text-[10px] text-slate-500">
                        #{item.attempt}
                      </span>
                      <span
                        className={cn(
                          "rounded-full px-2 py-0.5 text-[10px]",
                          item.status === "completed"
                            ? "bg-emerald-50 text-emerald-700"
                            : item.status === "running"
                              ? "bg-cyan-50 text-cyan-700"
                              : "bg-rose-50 text-rose-600",
                        )}
                      >
                        {statusLabel[item.status as keyof typeof statusLabel] ?? item.status}
                      </span>
                      <span className="text-slate-600">{stageLabel[item.stage as keyof typeof stageLabel] ?? item.stage}</span>
                    </div>
                    <div className="text-[10px] text-slate-500">
                      {formatDate(item.started_at)}
                      {item.finished_at ? ` → ${formatDate(item.finished_at)}` : ""}
                    </div>
                    {item.error ? (
                      <div className="w-full break-words rounded-lg bg-slate-50 px-3 py-2 font-mono text-[10px] text-slate-500">
                        {item.error}
                      </div>
                    ) : null}
                  </div>
                ))}
              </div>
            )}
          </section>
        </div>

        <div className="min-w-0 space-y-5">
          {task.status === "completed" && task.s3_key ? (
            <section className="panel p-4 sm:p-5">
              <div className="flex items-center gap-2 text-sm font-semibold text-slate-900">
                <Download className="h-4 w-4 text-emerald-700" />
                下载与分享
              </div>
              <div className="mt-4 space-y-3">
                <div>
                  <div className="field-label">临时链接有效期</div>
                  <select
                    value={expiry}
                    onChange={(event) => {
                      setExpiry(Number(event.target.value));
                      setDownloadLink(null);
                    }}
                    className="h-11 w-full rounded-xl border border-slate-200 bg-white px-3 text-base text-slate-700 outline-none focus:border-cyan-300 sm:h-9 sm:rounded-lg sm:text-xs"
                  >
                    <option value={3600}>1 小时</option>
                    <option value={86400}>24 小时</option>
                    <option value={7 * 24 * 3600}>7 天</option>
                  </select>
                </div>
                <div className="grid grid-cols-2 gap-2">
                  <Button
                    size="sm"
                    onClick={() => void startDownload()}
                    disabled={linkBusy !== null}
                  >
                    {linkBusy === "presign" ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <DownloadCloud className="h-3.5 w-3.5" />
                    )}
                    下载
                  </Button>
                  <Button
                    size="sm"
                    variant="outline"
                    onClick={() => void copyLink("presign")}
                    disabled={linkBusy !== null}
                  >
                    {linkBusy === "presign" ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <Clipboard className="h-3.5 w-3.5" />
                    )}
                    临时链接
                  </Button>
                  <Button
                    size="sm"
                    variant="outline"
                    className="col-span-2"
                    onClick={() => void copyLink("public")}
                    disabled={linkBusy !== null}
                  >
                    {linkBusy === "public" ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <Clipboard className="h-3.5 w-3.5" />
                    )}
                    复制公开链接
                  </Button>
                </div>
                {downloadLink ? (
                  <div className="rounded-xl border border-slate-200 bg-slate-50 p-3">
                    <div className="field-label">
                      {downloadLink.mode === "public" ? "公开链接" : "临时链接"}
                      {downloadLink.expires_at
                        ? ` · ${formatDate(downloadLink.expires_at)} 过期`
                        : " · 长期有效"}
                    </div>
                    <code className="mt-1 block break-all font-mono text-[10px] leading-relaxed text-slate-600">
                      {downloadLink.url}
                    </code>
                  </div>
                ) : null}
                <p className="text-[11px] leading-relaxed text-slate-500">
                  临时链接由 S3 即时签名，过期后需重新生成。公开链接使用该 S3 配置的公开访问基础
                  URL，需在设置中填写。
                </p>
              </div>
            </section>
          ) : null}

          <section className="panel p-4 sm:p-5">
            <div className="flex items-center gap-2 text-sm font-semibold text-slate-900">
              <DownloadCloud className="h-4 w-4 text-cyan-700" />
              来源
            </div>
            <div className="mt-4 space-y-3">
              <Info label="识别来源" value={(task.resolved_source ?? "—").toUpperCase()} />
              <Info label="主机" value={hostnameOf(task.url)} />
              <div>
                <div className="field-label">URL</div>
                <div className="flex items-start gap-2 rounded-xl border border-slate-200 bg-slate-50 p-3">
                  <code className="min-w-0 flex-1 break-all text-[11px] leading-relaxed text-slate-600">
                    {task.url}
                  </code>
                  <button
                    onClick={() => void copy(task.url, "URL")}
                    className="shrink-0 rounded-lg p-2 text-slate-500 hover:bg-slate-100 hover:text-slate-800 sm:p-1"
                    title="复制链接"
                    aria-label="复制链接"
                  >
                    <Clipboard className="h-4 w-4 sm:h-3.5 sm:w-3.5" />
                  </button>
                </div>
              </div>
              <Info label="内容类型" value={task.content_type ?? "—"} />
              <Info label="自定义请求头" value={task.has_custom_headers ? "已配置" : "无"} />
              {task.auth_username ? <Info label="Basic Auth" value={task.auth_username} /> : null}
            </div>
          </section>

          <section className="panel p-4 sm:p-5">
            <div className="flex items-center gap-2 text-sm font-semibold text-slate-900">
              <Server className="h-4 w-4 text-emerald-700" />
              目标位置
            </div>
            <div className="mt-4 space-y-3">
              <Info label="S3 配置" value={task.s3_config_id} mono />
              <Info label="存储桶" value={task.bucket} mono />
              <div>
                <div className="field-label">对象 Key</div>
                <div className="flex items-start gap-2 rounded-xl border border-slate-200 bg-slate-50 p-3">
                  <code className="min-w-0 flex-1 break-all text-[11px] leading-relaxed text-emerald-700/80">
                    s3://{task.bucket}/{task.s3_key ?? task.object_key ?? "auto"}
                  </code>
                  <button
                    onClick={() =>
                      void copy(
                        `s3://${task.bucket}/${task.s3_key ?? task.object_key ?? ""}`,
                        "S3 URI",
                      )
                    }
                    className="shrink-0 rounded-lg p-2 text-slate-500 hover:bg-slate-100 hover:text-slate-800 sm:p-1"
                    title="复制 S3 URI"
                    aria-label="复制 S3 URI"
                  >
                    <Clipboard className="h-4 w-4 sm:h-3.5 sm:w-3.5" />
                  </button>
                </div>
              </div>
              <Info label="覆盖策略" value={task.allow_overwrite ? "允许覆盖" : "保护已有对象"} />
              {task.s3_upload_id ? (
                <Info label="分片上传 ID" value={task.s3_upload_id} mono />
              ) : null}
            </div>
          </section>

          <section className="panel p-4 sm:p-5">
            <div className="flex items-center gap-2 text-sm font-semibold text-slate-900">
              <Cpu className="h-4 w-4 text-slate-600" />
              任务信息
            </div>
            <div className="mt-4 space-y-3">
              <Info label="任务 ID" value={task.id} mono />
              <Info label="尝试次数" value={String(task.attempt)} />
              <Info label="阶段" value={stageLabel[task.stage]} />
              <Info label="状态" value={statusLabel[task.status]} />
              <Info label="创建时间" value={formatDate(task.created_at)} />
              <Info label="开始时间" value={formatDate(task.started_at)} />
              <Info label="结束时间" value={formatDate(task.finished_at)} />
              <Info
                label="断点续传"
                value={
                  task.range_supported === null || task.range_supported === undefined
                    ? "未知"
                    : task.range_supported
                      ? "支持"
                      : "不支持"
                }
              />
              <Info label="临时数据量" value={formatBytes(task.temp_bytes)} />
            </div>
          </section>

        </div>
      </div>
    </div>
  );
}

function Metric({ label, value }: { label: string; value: string }) {
  return (
    <div className="min-w-0 rounded-xl border border-slate-200 bg-slate-50 px-2 py-2 text-right sm:min-w-[112px] sm:px-3">
      <div className="text-[9px] uppercase tracking-wider text-slate-600">{label}</div>
      <div className="truncate font-mono text-[11px] text-slate-800 sm:text-xs">{value}</div>
    </div>
  );
}

function Info({
  label,
  value,
  mono,
  className,
}: {
  label: string;
  value: React.ReactNode;
  mono?: boolean;
  className?: string;
}) {
  return (
    <div className={className}>
      <div className="field-label">{label}</div>
      <div
        className={cn(
          "break-words text-xs text-slate-700",
          mono && "font-mono text-[11px] text-slate-600",
        )}
      >
        {value}
      </div>
    </div>
  );
}
