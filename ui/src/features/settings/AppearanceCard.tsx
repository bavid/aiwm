import { useId, useState } from "react";
import { HelpHint } from "../../components/HelpHint";
import { getTheme, setTheme, type Theme } from "../../lib/theme";

const THEME_OPTIONS: { value: Theme; label: string }[] = [
  { value: "system", label: "System" },
  { value: "light", label: "Light" },
  { value: "dark", label: "Dark" },
];

/** Light or dark; takes effect at once. */
export function AppearanceCard() {
  const [theme, setThemeValue] = useState<Theme>(getTheme());
  const themeId = useId();

  const chooseTheme = (t: Theme) => {
    setTheme(t);
    setThemeValue(t);
  };


  return (
    <section className="card set-group">
      <header className="card__head">
        <h2>Appearance</h2>
        <span className="card__sub">
          applies instantly <HelpHint area="settings" setting="theme" describes={themeId} />
        </span>
      </header>
      <div id={themeId} className="segmented" role="radiogroup" aria-label="Theme">
        {THEME_OPTIONS.map((o) => (
          <button
            key={o.value}
            type="button"
            role="radio"
            aria-checked={theme === o.value}
            className="segmented__opt"
            onClick={() => chooseTheme(o.value)}
          >
            {o.label}
          </button>
        ))}
      </div>
    </section>
  );
}
