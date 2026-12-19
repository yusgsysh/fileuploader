import { ArrowDownToLine, ArrowUpFromLine, Database, Sprout } from "lucide-react";
import type { Task, TorrentProgress } from "@/types";
import {
  cn,
  formatBytes,
  formatDuration,
  formatSpeed,
  percentLabel,
  progressValue,
} from "@/lib/utils";
import { Progress } from "@/components/ui/primitives";

export function TaskProgress({
  task,
  compact = false,
}: {
  task: Task;
  compact?: boolean;
}) {
  const torrent = task.progress.torrent;
  if (torrent) {
    return <TorrentTaskProgress task={task} torrent={torrent} compact={compact} />;
  }
  return <GenericTaskProgress task={task} compact={compact} />;
}

function GenericTaskProgress({ task, compact }: { task: Task; compact: boolean }) {
  const download = task.progress.download_progress ?? task.progress.mega?.percentage ?? null;
  const upload = task.progress.upload_progress ?? null;
  const active = task.status === "running";
  const unknownDownload = active && download === null && task.downloaded_bytes > 0;
  const unknownUpload =
    active && upload === null && task.uploaded_bytes > 0 && task.downloaded_bytes > 0;

  return (
    <div className={cn("space-y-3", compact && "space-y-2")}>
      <div>
        <div className="mb-1.5 flex items-center justify-between gap-3 text-[11px]">
          <span className="inline-flex items-center gap-1.5 text-slate-600">
            <ArrowDownToLine className="h-3.5 w-3.5 text-cyan-600" />
            下载
          </span>
          <span className="flex items-center gap-2 font-mono text-slate-600">
            <span className="text-slate-700">
              {download === null ? formatBytes(task.downloaded_bytes) : percentLabel(download)}
            </span>
            <span className="text-[10px] text-slate-500">
              {formatSpeed(task.progress.download_speed_bps)}
            </span>
          </span>
        </div>
        {unknownDownload ? (
          <Progress indeterminate />
        ) : (
          <Progress
            value={progressValue(download)}
            barClassName="from-cyan-500 to-sky-500"
            className={cn(download === null && "opacity-40")}
          />
        )}
      </div>
      <div>
        <div className="mb-1.5 flex items-center justify-between gap-3 text-[11px]">
          <span className="inline-flex items-center gap-1.5 text-slate-600">
            <ArrowUpFromLine className="h-3.5 w-3.5 text-emerald-600" />
            上传
          </span>
          <span className="flex items-center gap-2 font-mono text-slate-600">
            <span className="text-slate-700">
              {upload === null ? formatBytes(task.uploaded_bytes) : percentLabel(upload)}
            </span>
            <span className="text-[10px] text-slate-500">
              {formatSpeed(task.progress.upload_speed_bps)}
            </span>
          </span>
        </div>
        {unknownUpload ? (
          <Progress indeterminate barClassName="from-emerald-500 to-teal-500" />
        ) : (
          <Progress
            value={progressValue(upload)}
            barClassName="from-emerald-500 to-teal-500"
            className={cn(upload === null && "opacity-40")}
          />
        )}
      </div>
      {!compact ? (
        <div className="flex flex-wrap items-center justify-between gap-2 border-t border-slate-200 pt-2 text-[11px] text-slate-500">
          <span>
            已下载 {formatBytes(task.downloaded_bytes)} · 已上传{" "}
            {formatBytes(task.uploaded_bytes)}
          </span>
          <span>
            {task.total_bytes ? `共 ${formatBytes(task.total_bytes)}` : "大小未知"}
            {task.progress.eta_secs !== null && task.progress.eta_secs !== undefined
              ? ` · 剩余 ${formatDuration(task.progress.eta_secs)}`
              : ""}
          </span>
        </div>
      ) : null}
    </div>
  );
}

function TorrentTaskProgress({
  task,
  torrent,
  compact,
}: {
  task: Task;
  torrent: TorrentProgress;
  compact: boolean;
}) {
  const active = task.status === "running";
  const download = task.progress.download_progress ?? null;
  const s3Upload = task.progress.upload_progress ?? null;
  const target = torrent.share_ratio_target;
  const seedingPercent =
    target > 0
      ? progressValue((torrent.share_ratio / target) * 100)
      : null;
  const seedingIndeterminate = target <= 0 && active && task.stage !== "uploading" && task.stage !== "finalizing";
  const s3Speed =
    task.stage === "uploading" && active ? task.progress.upload_speed_bps : 0;

  return (
    <div className={cn("space-y-3", compact && "space-y-2")}>
      <div>
        <div className="mb-1.5 flex items-center justify-between gap-3 text-[11px]">
          <span className="inline-flex items-center gap-1.5 text-slate-600">
            <ArrowDownToLine className="h-3.5 w-3.5 text-cyan-600" />
            BT 下载
          </span>
          <span className="flex items-center gap-2 font-mono text-slate-600">
            <span className="text-slate-700">
              {download === null ? formatBytes(torrent.downloaded_bytes) : percentLabel(download)}
            </span>
            <span className="text-[10px] text-slate-500">
              {formatSpeed(torrent.download_speed_bps)}
            </span>
          </span>
        </div>
        <Progress
          value={progressValue(download)}
          barClassName="from-cyan-500 to-sky-500"
          className={cn(download === null && "opacity-40")}
        />
      </div>

      <div>
        <div className="mb-1.5 flex items-center justify-between gap-3 text-[11px]">
          <span className="inline-flex items-center gap-1.5 text-slate-600">
            <Sprout className="h-3.5 w-3.5 text-amber-600" />
            BT 做种上传
          </span>
          <span className="flex items-center gap-2 font-mono text-slate-600">
            <span className="text-slate-700">
              {target > 0
                ? `共享率 ${torrent.share_ratio.toFixed(2)} / ${target.toFixed(2)}`
                : formatBytes(torrent.uploaded_bytes)}
            </span>
            <span className="text-[10px] text-slate-500">
              {formatSpeed(torrent.upload_speed_bps)}
            </span>
          </span>
        </div>
        <Progress
          value={seedingPercent ?? undefined}
          indeterminate={seedingIndeterminate}
          barClassName="from-amber-500 to-orange-500"
          className={cn(seedingPercent === null && !seedingIndeterminate && "opacity-40")}
        />
      </div>

      <div>
        <div className="mb-1.5 flex items-center justify-between gap-3 text-[11px]">
          <span className="inline-flex items-center gap-1.5 text-slate-600">
            <Database className="h-3.5 w-3.5 text-emerald-600" />
            S3 上传
          </span>
          <span className="flex items-center gap-2 font-mono text-slate-600">
            <span className="text-slate-700">
              {s3Upload === null ? formatBytes(task.uploaded_bytes) : percentLabel(s3Upload)}
            </span>
            <span className="text-[10px] text-slate-500">
              {formatSpeed(s3Speed)}
            </span>
          </span>
        </div>
        <Progress
          value={progressValue(s3Upload)}
          barClassName="from-emerald-500 to-teal-500"
          className={cn(s3Upload === null && "opacity-40")}
        />
      </div>

      {!compact ? (
        <div className="flex flex-wrap items-center justify-between gap-2 border-t border-slate-200 pt-2 text-[11px] text-slate-500">
          <span>
            BT 已下载 {formatBytes(torrent.downloaded_bytes)} · BT 已上传{" "}
            {formatBytes(torrent.uploaded_bytes)} · S3 已上传 {formatBytes(task.uploaded_bytes)}
          </span>
          <span>
            {task.total_bytes ? `共 ${formatBytes(task.total_bytes)}` : "大小未知"}
            {task.progress.eta_secs !== null && task.progress.eta_secs !== undefined
              ? ` · 剩余 ${formatDuration(task.progress.eta_secs)}`
              : ""}
            {` · Peer ${torrent.peers}`}
            {target > 0
              ? ` · 共享率 ${torrent.share_ratio.toFixed(2)} / ${target.toFixed(2)}`
              : ""}
          </span>
        </div>
      ) : null}
    </div>
  );
}
