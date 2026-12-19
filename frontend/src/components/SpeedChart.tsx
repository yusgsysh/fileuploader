import { useId } from "react";
import { formatSpeed } from "@/lib/utils";

export interface SpeedSample {
  at: number;
  download: number;
  upload: number;
  seed?: number;
}

export function SpeedChart({
  samples,
  torrent = false,
}: {
  samples: SpeedSample[];
  torrent?: boolean;
}) {
  const id = useId().replace(/:/g, "");
  const width = 720;
  const height = 170;
  const padX = 8;
  const padY = 14;
  const data = samples.slice(-120);
  const max = Math.max(
    1,
    ...data.flatMap((s) => [s.download, s.upload, torrent ? (s.seed ?? 0) : 0]),
  );
  const x = (index: number) =>
    data.length <= 1
      ? padX
      : padX + (index / (data.length - 1)) * (width - padX * 2);
  const y = (value: number) =>
    height - padY - (Math.max(0, value) / max) * (height - padY * 2);

  type Key = "download" | "upload" | "seed";
  const line = (key: Key) =>
    data.map((sample, index) => `${x(index)},${y(sample[key] ?? 0)}`).join(" ");
  const area = (key: Key) => {
    if (!data.length) return "";
    return `${padX},${height - padY} ${line(key)} ${x(data.length - 1)},${height - padY}`;
  };

  return (
    <div className="w-full">
      <div className="mb-2 flex flex-wrap items-center justify-between gap-2 text-[11px] text-slate-500">
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1 sm:gap-x-4">
          <span className="inline-flex items-center gap-1.5">
            <span className="h-1.5 w-3 rounded-full bg-cyan-500" />
            {torrent ? "BT 下载" : "下载"}
          </span>
          <span className="inline-flex items-center gap-1.5">
            <span className="h-1.5 w-3 rounded-full bg-emerald-500" />
            {torrent ? "S3 上传" : "上传"}
          </span>
          {torrent ? (
            <span className="inline-flex items-center gap-1.5">
              <span className="h-1.5 w-3 rounded-full bg-amber-500" />
              BT 做种上传
            </span>
          ) : null}
        </div>
        <span className="font-mono">峰值 {formatSpeed(max)}</span>
      </div>
      <div className="relative overflow-hidden rounded-xl border border-slate-200 bg-white">
        {!data.length ? (
          <div className="grid h-[140px] place-items-center text-xs text-slate-600 sm:h-[170px]">
            等待传输采样…
          </div>
        ) : (
          <svg viewBox={`0 0 ${width} ${height}`} className="h-[140px] w-full sm:h-[170px]" preserveAspectRatio="none">
            <defs>
              <linearGradient id={`down-${id}`} x1="0" y1="0" x2="0" y2="1">
                <stop offset="0%" stopColor="#0891b2" stopOpacity="0.18" />
                <stop offset="100%" stopColor="#0891b2" stopOpacity="0" />
              </linearGradient>
              <linearGradient id={`up-${id}`} x1="0" y1="0" x2="0" y2="1">
                <stop offset="0%" stopColor="#059669" stopOpacity="0.16" />
                <stop offset="100%" stopColor="#059669" stopOpacity="0" />
              </linearGradient>
              <linearGradient id={`seed-${id}`} x1="0" y1="0" x2="0" y2="1">
                <stop offset="0%" stopColor="#d97706" stopOpacity="0.14" />
                <stop offset="100%" stopColor="#d97706" stopOpacity="0" />
              </linearGradient>
            </defs>
            {[0.25, 0.5, 0.75].map((ratio) => (
              <line
                key={ratio}
                x1={padX}
                x2={width - padX}
                y1={padY + ratio * (height - padY * 2)}
                y2={padY + ratio * (height - padY * 2)}
                stroke="rgba(100,116,139,0.16)"
                strokeWidth="1"
              />
            ))}
            <polygon points={area("download")} fill={`url(#down-${id})`} />
            <polygon points={area("upload")} fill={`url(#up-${id})`} />
            {torrent ? <polygon points={area("seed")} fill={`url(#seed-${id})`} /> : null}
            <polyline
              points={line("download")}
              fill="none"
              stroke="#0891b2"
              strokeWidth="2"
              strokeLinejoin="round"
              strokeLinecap="round"
            />
            <polyline
              points={line("upload")}
              fill="none"
              stroke="#059669"
              strokeWidth="2"
              strokeLinejoin="round"
              strokeLinecap="round"
            />
            {torrent ? (
              <polyline
                points={line("seed")}
                fill="none"
                stroke="#d97706"
                strokeWidth="2"
                strokeLinejoin="round"
                strokeLinecap="round"
              />
            ) : null}
          </svg>
        )}
      </div>
    </div>
  );
}
