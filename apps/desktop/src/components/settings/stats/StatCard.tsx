import React from "react";

interface StatCardProps {
  label: string;
  value: string;
  description: string;
  unavailable?: boolean;
  unavailableLabel?: string;
}

export const statCardClass =
  "flex min-h-36 w-[78%] shrink-0 snap-start md:w-[46%] xl:w-[31%] flex-col rounded-2xl border border-line/12 bg-mid-gray/5 px-5 py-4";

export const StatCard: React.FC<StatCardProps> = ({
  label,
  value,
  description,
  unavailable,
  unavailableLabel,
}) => (
  <div className={statCardClass}>
    <p className="text-xs font-semibold text-logo-primary">{label}</p>
    <p className="mt-3 font-serif text-3xl tracking-tight tabular-nums text-text">
      {value}
    </p>
    <p className="mt-2 text-xs text-mid-gray">{description}</p>
    {unavailable && unavailableLabel && (
      <p className="mt-1 text-[11px] leading-tight text-mid-gray">
        {unavailableLabel}
      </p>
    )}
  </div>
);
