package main

import (
	"github.com/jackc/pgx/v5"
	"testing"
)

func TestConnectionSettings(t *testing.T) {
	t.Setenv("PGHOST", "db.example.supabase.co")
	t.Setenv("PGSSLMODE", "verify-full")
	t.Setenv("PGSSLROOTCERT", "")
	cfg, err := pgx.ParseConfig("")
	if err != nil {
		t.Fatal(err)
	}
	if cfg.TLSConfig == nil || cfg.TLSConfig.InsecureSkipVerify || len(cfg.Fallbacks) > 0 {
		t.Fatal("expected verified TLS without fallback")
	}
}
