import React from "react";
import ReactDOM from "react-dom/client";
import { ThemeProvider, createTheme, CssBaseline } from "@mui/material";
import { useMemo, useState } from "react";
import App from "./App";

type ThemeMode = "light" | "dark";

const getInitialMode = (): ThemeMode => {
  if (typeof window === "undefined") return "light";
  return window.localStorage.getItem("transit-theme") === "dark" ? "dark" : "light";
};

const makeTheme = (mode: ThemeMode) => createTheme({
  palette: {
    mode,
    primary: {
      main: "#6366f1",
    },
    secondary: {
      main: "#a855f7",
    },
    background: {
      default: mode === "dark" ? "#09090b" : "#f6f7fb",
      paper: mode === "dark" ? "#0f0f12" : "#ffffff",
    },
    success: {
      main: mode === "dark" ? "#22c55e" : "#16834b",
    },
    warning: {
      main: mode === "dark" ? "#f59e0b" : "#b26a00",
    },
    error: {
      main: mode === "dark" ? "#ef4444" : "#c4364a",
    },
    text: {
      primary: mode === "dark" ? "#fafafa" : "#172033",
      secondary: mode === "dark" ? "#a1a1aa" : "#687386",
    },
    divider: mode === "dark" ? "#27272a" : "#e3e8ef",
  },
  typography: {
    fontFamily: '"Inter", -apple-system, BlinkMacSystemFont, "SF Pro Text", system-ui, sans-serif',
    fontSize: 13,
  },
  shape: {
    borderRadius: 8,
  },
  components: {
    MuiCssBaseline: {
      styleOverrides: {
        body: {
          scrollbarWidth: "thin",
          scrollbarColor: mode === "dark" ? "#27272a transparent" : "#cbd2df transparent",
          "&::-webkit-scrollbar": {
            width: "6px",
            height: "6px",
          },
          "&::-webkit-scrollbar-track": {
            background: "transparent",
          },
          "&::-webkit-scrollbar-thumb": {
            background: mode === "dark" ? "#27272a" : "#cbd2df",
            borderRadius: "3px",
          },
          "&::-webkit-scrollbar-thumb:hover": {
            background: mode === "dark" ? "#52525b" : "#9aa5b5",
          },
        },
      },
    },
    MuiButton: {
      styleOverrides: {
        root: {
          textTransform: "none",
        },
      },
    },
    MuiIconButton: {
      styleOverrides: {
        root: {
          borderRadius: 8,
        },
      },
    },
    MuiDialog: {
      styleOverrides: {
        paper: {
          backgroundImage: "none",
          backgroundColor: mode === "dark" ? "#131316" : "#ffffff",
          border: `1px solid ${mode === "dark" ? "#27272a" : "#e3e8ef"}`,
          borderRadius: 12,
        },
      },
    },
    MuiMenu: {
      styleOverrides: {
        paper: {
          backgroundImage: "none",
          backgroundColor: mode === "dark" ? "#131316" : "#ffffff",
          border: `1px solid ${mode === "dark" ? "#27272a" : "#e3e8ef"}`,
        },
      },
    },
    MuiDialogTitle: {
      styleOverrides: {
        root: {
          fontSize: 15,
          fontWeight: 600,
          padding: "20px 24px 8px",
        },
      },
    },
    MuiDialogActions: {
      styleOverrides: {
        root: {
          padding: "12px 24px 20px",
        },
      },
    },
    MuiOutlinedInput: {
      styleOverrides: {
        root: {
          backgroundColor: mode === "dark" ? "rgba(255, 255, 255, 0.03)" : "#ffffff",
          "& .MuiOutlinedInput-notchedOutline": { borderColor: mode === "dark" ? "#2e2e33" : "#cbd2df" },
          "&:hover .MuiOutlinedInput-notchedOutline": { borderColor: mode === "dark" ? "#46464d" : "#8d99aa" },
        },
      },
    },
  },
});

function Root() {
  const [mode, setMode] = useState<ThemeMode>(getInitialMode);
  const theme = useMemo(() => makeTheme(mode), [mode]);
  const toggleMode = () => {
    const next = mode === "light" ? "dark" : "light";
    setMode(next);
    window.localStorage.setItem("transit-theme", next);
  };

  return (
    <ThemeProvider theme={theme}>
      <CssBaseline />
      <App themeMode={mode} onToggleTheme={toggleMode} />
    </ThemeProvider>
  );
}

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <Root />
  </React.StrictMode>
);
