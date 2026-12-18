import * as React from "react";
import { cn } from "@/lib/utils";

type Variant = "default" | "secondary" | "outline" | "ghost" | "destructive" | "subtle";
type Size = "sm" | "md" | "lg" | "icon";

const variants: Record<Variant, string> = {
  default:
    "bg-primary text-primary-foreground shadow-[0_6px_24px_-10px_hsl(var(--primary)/0.9)] hover:bg-cyan-700",
  secondary: "bg-secondary text-secondary-foreground hover:bg-secondary/80",
  outline:
    "border border-slate-200 bg-white text-foreground hover:border-cyan-200 hover:bg-slate-100",
  ghost: "text-muted-foreground hover:bg-slate-100 hover:text-foreground",
  destructive: "bg-destructive text-destructive-foreground hover:bg-rose-500",
  subtle: "bg-cyan-50 text-cyan-700 hover:bg-cyan-100 border border-cyan-200",
};

const sizes: Record<Size, string> = {
  sm: "h-10 rounded-lg px-3 text-xs sm:h-8",
  md: "h-11 rounded-xl px-4 text-sm sm:h-10",
  lg: "h-12 rounded-xl px-6 text-sm",
  icon: "h-10 w-10 rounded-lg sm:h-9 sm:w-9",
};

export interface ButtonProps
  extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: Variant;
  size?: Size;
}

export const Button = React.forwardRef<HTMLButtonElement, ButtonProps>(
  ({ className, variant = "default", size = "md", type = "button", ...props }, ref) => (
    <button
      ref={ref}
      type={type}
      className={cn(
        "inline-flex select-none items-center justify-center gap-2 whitespace-nowrap font-medium transition-all duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring/60 disabled:pointer-events-none disabled:opacity-45 active:translate-y-px",
        variants[variant],
        sizes[size],
        className,
      )}
      {...props}
    />
  ),
);
Button.displayName = "Button";
