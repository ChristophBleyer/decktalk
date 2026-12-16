package main

import (
	"context"
	_ "embed"
	"errors"
	"flag"
	"fmt"
	"github.com/jackc/pgx/v5"
	"os"
	"os/signal"
	"time"
)

//go:embed schema.sql
var schema string
var ratings = map[string]int{"Again": 1, "Hard": 2, "Good": 3, "Easy": 4}

func open(ctx context.Context) (*pgx.Conn, error) {
	cfg, err := pgx.ParseConfig("")
	if err != nil || cfg.Host == "" || cfg.TLSConfig == nil || cfg.TLSConfig.InsecureSkipVerify || len(cfg.Fallbacks) > 0 {
		return nil, errors.New("set PGHOST, PGUSER, PGDATABASE, PGPASSWORD and PGSSLMODE=verify-full")
	}
	cfg.ConnectTimeout = 10 * time.Second
	db, err := pgx.ConnectConfig(ctx, cfg)
	if err != nil {
		return nil, errors.New("database connection failed. Check credentials, host, port and TLS")
	}
	var locked bool
	if err = db.QueryRow(ctx, "select pg_try_advisory_lock(324118409)").Scan(&locked); err != nil || !locked {
		db.Close(ctx)
		return nil, errors.New("another bridge is running or session locks unavailable")
	}
	if _, err = db.Exec(ctx, "listen decktalk_grade"); err != nil {
		db.Close(ctx)
		return nil, err
	}
	return db, nil
}

type relay struct {
	db        *pgx.Conn
	reconnect func(context.Context) (*pgx.Conn, error)
}

func (r *relay) close() {
	ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
	defer cancel()
	r.db.Close(ctx)
}
func (r *relay) publish(ctx context.Context, c card, count int, state string) (string, error) {
	var key string
	err := r.db.QueryRow(ctx, `insert into decktalk.slot(id,ticket,state,question,answer,reviewed,expires)
 values(true,gen_random_uuid(),$1,$2,$3,$4,now()+interval '10 minutes')
 on conflict(id) do update set ticket=excluded.ticket,state=excluded.state,question=excluded.question,
 answer=excluded.answer,reviewed=excluded.reviewed,expires=excluded.expires,grade=null returning ticket::text`,
		state, c.Question, c.Answer, count).Scan(&key)
	return key, err
}

// Register LISTEN before inspecting the row, including after a reconnect.
// A notification is only a wakeup. The row is the source of truth.
func (r *relay) wait(parent context.Context, ticket string) (string, error) {
	ctx, cancel := context.WithTimeout(parent, 10*time.Minute)
	defer cancel()
	for ctx.Err() == nil {
		var state, g string
		err := r.db.QueryRow(ctx, `select state,coalesce(grade,'') from decktalk.slot where ticket=$1::text::uuid and expires>now()`, ticket).Scan(&state, &g)
		if errors.Is(err, pgx.ErrNoRows) {
			return "", errors.New("expired or replaced session")
		}
		if err == nil && state == "queued" {
			// Never retry an ambiguous claim.
			tag, e := r.db.Exec(ctx, `update decktalk.slot set state='applying' where ticket=$1::text::uuid and state='queued' and grade=$2 and expires>now()`, ticket, g)
			if e != nil || tag.RowsAffected() != 1 {
				return "", errors.New("claim failed")
			}
			return g, nil
		}
		if err == nil {
			if state != "ready" {
				return "", errors.New("unexpected state")
			}
			w, stop := context.WithTimeout(ctx, 30*time.Second)
			_, err = r.db.WaitForNotification(w)
			stop()
			if err == nil || errors.Is(err, context.DeadlineExceeded) {
				continue
			}
		}
		if ctx.Err() != nil {
			break
		}
		if r.reconnect == nil {
			return "", err
		}
		r.close()
		var db *pgx.Conn
		for i := 0; i < 4; i++ {
			select {
			case <-ctx.Done():
				return "", ctx.Err()
			case <-time.After(time.Second << i):
			}
			db, err = r.reconnect(ctx)
			if err == nil {
				break
			}
		}
		if err != nil {
			return "", err
		}
		r.db = db
	}
	return "", ctx.Err()
}
func (r *relay) study(ctx context.Context, a reviewer, limit int) (err error) {
	count := 0
	defer func() {
		if err != nil {
			cleanup, cancel := context.WithTimeout(context.Background(), 3*time.Second)
			defer cancel()
			if _, e := r.publish(cleanup, card{}, count, "stopped"); e != nil {
				fmt.Println("Cleanup failed. Run -clear when connected.")
			}
		}
	}()
	for count < limit {
		c, e := a.current(ctx)
		if e != nil {
			return e
		}
		if c.ID == 0 {
			if count == 0 {
				return errors.New("no card available. Check due cards and reviewer")
			}
			break
		}
		key, e := r.publish(ctx, c, count, "ready")
		if e != nil {
			return e
		}
		fmt.Println("Ready for Live • card", count+1)
		g, e := r.wait(ctx, key)
		if e != nil {
			return e
		}
		if g == "Stop" {
			_, err = r.publish(ctx, card{}, count, "stopped")
			return err
		}
		ease, ok := ratings[g]
		if !ok {
			return errors.New("invalid rating")
		}
		if e = a.grade(ctx, c, ease); e != nil {
			return fmt.Errorf("check review history before restarting, never retry blindly: %w", e)
		}
		count++
		fmt.Printf("Recorded %d • %s\n", count, g)
		if count < limit {
			select {
			case <-ctx.Done():
				return ctx.Err()
			case <-time.After(750 * time.Millisecond):
			}
		}
	}
	_, err = r.publish(ctx, card{}, count, "done")
	return err
}
func run(ctx context.Context) error {
	cloud := flag.Bool("cloud", false, "serve iPhone-initiated sessions")
	deck := flag.String("deck", "", "exact deck name")
	apply := flag.Bool("apply", false, "allow real reviews, requires -deck")
	list := flag.Bool("list", false, "list local decks and exit")
	clear := flag.Bool("clear", false, "delete saved session and exit")
	limit := flag.Int("limit", 10, "maximum grades (1-100)")
	flag.Parse()
	local := anki{"http://127.0.0.1:8765"}
	if *list {
		var names []string
		if err := local.call(ctx, "deckNames", map[string]any{}, &names); err != nil {
			return err
		}
		for _, n := range names {
			fmt.Println(n)
		}
		return nil
	}
	if *apply != (*deck != "") || *limit < 1 || *limit > 100 || flag.NArg() != 0 {
		return errors.New("use -apply with -deck and a limit of 1–100")
	}
	db, err := open(ctx)
	if err != nil {
		return err
	}
	r := relay{db, open}
	defer r.close()
	if _, err = db.Exec(ctx, schema); err != nil {
		return err
	}
	if *cloud {
		return r.serve(ctx, *limit)
	}
	if *clear {
		_, err = db.Exec(ctx, "delete from decktalk.slot")
		return err
	}
	var a reviewer = simulation()
	if *apply {
		fmt.Println("REAL REVIEWS •", *deck)
		if err = local.button(ctx, "guiDeckReview", map[string]any{"name": *deck}); err != nil {
			return err
		}
		time.Sleep(time.Second)
		a = local
	} else {
		fmt.Println("SIMULATION • Anki is untouched")
	}
	return r.study(ctx, a, *limit)
}
func main() {
	ctx, cancel := signal.NotifyContext(context.Background(), os.Interrupt)
	defer cancel()
	if err := run(ctx); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
