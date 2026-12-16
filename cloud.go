package main

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"os/exec"
	"time"
)

type headless struct {
	in  *json.Encoder
	out *json.Decoder
}

func (a headless) current(ctx context.Context) (card, error) {
	var c card
	if err := a.in.Encode("next"); err != nil {
		return c, err
	}
	if err := a.out.Decode(&c); err != nil {
		return c, err
	}
	c.Question = plain(c.Question)
	c.Answer = plain(c.Answer)
	if c.ID != 0 && (c.Question == "" || c.Answer == "" || len(c.Question)+len(c.Answer) > 12000) {
		return card{}, errors.New("unsupported text card")
	}
	return c, nil
}
func (a headless) grade(ctx context.Context, c card, ease int) error {
	if err := a.in.Encode(map[string]any{"id": c.ID, "ease": ease}); err != nil {
		return err
	}
	var ack struct{ Saved bool }
	if err := a.out.Decode(&ack); err != nil || !ack.Saved {
		return errors.New("Anki sync unconfirmed")
	}
	return nil
}

func (r *relay) cloudSession(ctx context.Context, limit int) error {
	ctx, cancel := context.WithTimeout(ctx, 2*time.Hour)
	defer cancel()
	if os.Getenv("REAL_REVIEWS") != "yes" {
		return r.study(ctx, simulation(), limit)
	}
	cmd := exec.CommandContext(ctx, "python", "-u", "/app/worker.py")
	cmd.Env = []string{"PATH=" + os.Getenv("PATH"), "HOME=/data", "DECK=" + os.Getenv("DECK"), "SYNC_USER1=" + os.Getenv("SYNC_USER1"), "TZ=" + os.Getenv("TZ")}
	cmd.Stderr = os.Stderr
	stdin, err := cmd.StdinPipe()
	if err != nil {
		return err
	}
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		return err
	}
	if err = cmd.Start(); err != nil {
		return err
	}
	err = r.study(ctx, headless{json.NewEncoder(stdin), json.NewDecoder(stdout)}, limit)
	stdin.Close()
	if e := cmd.Wait(); err == nil {
		err = e
	}
	return err
}

// Refresh the idle lease and atomically claim only a pending start request.
func (r *relay) serve(ctx context.Context, limit int) error {
	if _, err := r.publish(ctx, card{}, 0, "idle"); err != nil {
		return err
	}
	fmt.Println("Cloud bridge ready. Waiting for start_review().")
	for ctx.Err() == nil {
		var state string
		err := r.db.QueryRow(ctx, `update decktalk.slot set
 state=case when state='starting' and expires>now() then 'loading'
            when state='starting' then 'idle' else state end,
 expires=now()+interval '2 minutes'
 where state in ('starting','idle','done','stopped') returning state`).Scan(&state)
		if err != nil {
			return err
		}
		if state == "loading" {
			if err = r.cloudSession(ctx, limit); err != nil {
				fmt.Println("Session interrupted. Check sync and review history before restarting.")
				if _, e := r.publish(ctx, card{}, 0, "stopped"); e != nil {
					return e
				}
			}
			continue
		}
		w, cancel := context.WithTimeout(ctx, 45*time.Second)
		_, err = r.db.WaitForNotification(w)
		cancel()
		if err != nil && !errors.Is(err, context.DeadlineExceeded) {
			return err
		}
	}
	return ctx.Err()
}
