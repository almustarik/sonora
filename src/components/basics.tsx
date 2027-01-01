import { Disc3, Heart } from "lucide-react";
import { type ButtonHTMLAttributes, type ReactNode, useEffect, useState } from "react";
import { attempt, ipc } from "../lib/ipc";
import { useFavourite } from "../stores/library";
import { type Route, useUi } from "../stores/ui";

type ButtonProps = ButtonHTMLAttributes<HTMLButtonElement>;

export function IconButton({ label, className = "", ...rest }: ButtonProps & { label: string }) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      className={`grid size-9 shrink-0 place-items-center rounded-full text-soft transition-colors hover:bg-raised hover:text-ink disabled:opacity-35 disabled:hover:bg-transparent ${className}`}
      {...rest}
    />
  );
}

export function Button({ lit, className = "", ...rest }: ButtonProps & { lit?: boolean }) {
  const look = lit
    ? "bg-amber text-cabinet hover:brightness-110"
    : "bg-raised text-ink hover:bg-edge";
  return (
    <button
      type="button"
      className={`inline-flex h-9 items-center gap-2 rounded-md px-4 font-medium transition disabled:opacity-40 ${look} ${className}`}
      {...rest}
    />
  );
}

export function Artwork({ hash, large, className = "" }: {
  hash: string | null | undefined;
  large?: boolean;
  className?: string;
}) {
  const [broken, setBroken] = useState(false);
  useEffect(() => setBroken(false), [hash]);
  return (
    <span className={`block shrink-0 overflow-hidden rounded-[3px] bg-raised ${className}`}>
      {hash && !broken ? (
        <img
          src={`http://artwork.localhost/${hash}/${large ? "l" : "s"}`}
          alt=""
          draggable={false}
          decoding="async"
          className="size-full object-cover"
          onError={() => setBroken(true)}
        />
      ) : (
        <span className="grid size-full place-items-center text-edge">
          <Disc3 className="size-2/5" strokeWidth={1.25} />
        </span>
      )}
    </span>
  );
}

export function FavouriteButton({ track, className = "" }: {
  track: { id: number; title: string; favourite: boolean };
  className?: string;
}) {
  const on = useFavourite(track);
  return (
    <IconButton
      label={on ? `Remove ${track.title} from favourites` : `Add ${track.title} to favourites`}
      aria-pressed={on}
      className={`${on ? "!text-amber" : ""} ${className}`}
      onClick={(e) => {
        e.stopPropagation();
        void attempt(ipc.setFavourite(track.id, !on));
      }}
    >
      <Heart className="size-4" fill={on ? "currentColor" : "none"} />
    </IconButton>
  );
}

/** Text that opens a page. */
export function Link({ to, className = "", children, ...rest }: ButtonProps & { to: Route }) {
  const go = useUi((s) => s.go);
  return (
    <button
      type="button"
      className={`max-w-full truncate text-left hover:text-ink hover:underline ${className}`}
      onDoubleClick={(e) => e.stopPropagation()}
      onClick={(e) => {
        e.stopPropagation();
        go(to);
      }}
      {...rest}
    >
      {children}
    </button>
  );
}

export function Empty({ title, children }: { title: string; children?: ReactNode }) {
  return (
    <div className="px-8 py-16">
      <h2 className="text-lg">{title}</h2>
      <div className="mt-2 max-w-[56ch] leading-relaxed text-soft">{children}</div>
    </div>
  );
}

export function PageTitle({ title, detail, children }: {
  title: string;
  detail?: ReactNode;
  children?: ReactNode;
}) {
  return (
    <header className="flex flex-wrap items-end justify-between gap-x-6 gap-y-4 px-8 pt-6 pb-5">
      <div className="min-w-0">
        <h1 className="truncate text-title">{title}</h1>
        {detail && <p className="tabular mt-1 text-soft">{detail}</p>}
      </div>
      {children && <div className="flex flex-wrap items-center gap-2">{children}</div>}
    </header>
  );
}
