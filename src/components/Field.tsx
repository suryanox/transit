import { ReactNode } from "react";
import { Box, Typography } from "@mui/material";

interface FieldProps {
  label: string;
  hint?: string;
  children: ReactNode;
  grow?: boolean;
  width?: number;
}

export function Field({ label, hint, children, grow = true, width }: FieldProps) {
  return (
    <Box sx={{ minWidth: 0, flex: grow ? 1 : "none", width }}>
      <Typography component="label" sx={{ display: "block", mb: 0.75, fontSize: 12, color: "text.secondary" }}>
        {label}
      </Typography>
      {children}
      {hint && (
        <Typography sx={{ mt: 0.75, fontSize: 11.5, color: "text.disabled" }}>{hint}</Typography>
      )}
    </Box>
  );
}
