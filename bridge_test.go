package main

import (
	"context"
	"encoding/json"
	"github.com/jackc/pgx/v5"
	"net/http"
	"net/http/httptest"
	"os"
	"testing"
	"time"
)

func TestAnki(t *testing.T) {
	for _, race := range []bool{false, true} {
		shown, graded := false, 0
		srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			var in struct {
				Action string
				Params map[string]any
			}
			json.NewDecoder(r.Body).Decode(&in)
			var out any = true
			switch in.Action {
			case "guiCurrentCard":
				id := 1
				if race && shown {
					id = 2
				}
				out = map[string]any{"cardId": id, "question": "<style>bad</style>A &amp; B", "answer": "A<hr id=answer>Good<br>answer[sound:x]", "buttons": []int{1, 2, 3, 4}}
			case "guiShowAnswer":
				shown = true
			case "guiAnswerCard":
				graded++
				if in.Params["ease"] != float64(3) {
					t.Error("wrong ease")
				}
			default:
				t.Error(in.Action)
			}
			json.NewEncoder(w).Encode(map[string]any{"result": out, "error": nil})
		}))
		a := anki{srv.URL}
		ctx := context.Background()
		c, err := a.current(ctx)
		if err != nil || c != (card{1, "A & B", "Good answer"}) {
			t.Fatal(c, err)
		}
		err = a.grade(ctx, c, 3)
		srv.Close()
		if race && (err == nil || graded != 0) || !race && (err != nil || graded != 1) {
			t.Fatal(err, graded)
		}
	}
}
func TestPostgres(t *testing.T) {
	if os.Getenv("DECKTALK_TEST") != "local" {
		t.Skip("requires disposable local postgres")
	}
	ctx, cancel := context.WithTimeout(context.Background(), 12*time.Second)
	defer cancel()
	connect := func(ctx context.Context) (*pgx.Conn, error) {
		db, e := pgx.Connect(ctx, "postgresql://127.0.0.1:55123/postgres?sslmode=disable")
		if e == nil {
			_, e = db.Exec(ctx, "listen decktalk_grade")
		}
		return db, e
	}
	db, err := connect(ctx)
	if err != nil {
		t.Fatal(err)
	}
	r := relay{db, connect}
	defer r.close()
	client, err := connect(ctx)
	if err != nil {
		t.Fatal(err)
	}
	defer client.Close(ctx)
	for i := 0; i < 2; i++ {
		if _, err = db.Exec(ctx, schema); err != nil {
			t.Fatal(err)
		}
	}
	key, err := r.publish(ctx, card{1, "Q", "A"}, 0, "ready")
	if err != nil {
		t.Fatal(err)
	}
	submit := func(ticket, g, expect string) {
		var got string
		if err := client.QueryRow(ctx, "select decktalk.submit($1::text::uuid,$2)", ticket, g).Scan(&got); err != nil || got != expect {
			t.Fatalf("%v %q expected %s", err, got, expect)
		}
	}
	submit(key, "bad", "invalid")
	submit(key, "Easy", "queued")
	submit(key, "Good", "stale")
	db.Close(ctx)
	if g, e := r.wait(ctx, key); e != nil || g != "Easy" {
		t.Fatal(g, e)
	}
	d := simulation()
	done := make(chan error, 1)
	go func() { done <- r.study(ctx, d, 3) }()
	for _, grade := range []string{"Good", "Again", "Hard"} {
		var ticket string
		for ticket == "" {
			time.Sleep(25 * time.Millisecond)
			if e := client.QueryRow(ctx, "select coalesce(decktalk.current_card()->>'ticket','')").Scan(&ticket); e != nil {
				t.Fatal(e)
			}
		}
		var answer string
		if e := client.QueryRow(ctx, "select decktalk.reference($1::text::uuid)", ticket).Scan(&answer); e != nil || answer == "" {
			t.Fatal(e)
		}
		submit(key, "Good", "stale")
		submit(ticket, grade, "queued")
		submit(ticket, grade, "stale")
		key = ticket
	}
	if e := <-done; e != nil {
		t.Fatal(e)
	}
	var ok bool
	if e := client.QueryRow(ctx, "select state='done' and reviewed=3 and question='' and answer='' from decktalk.slot").Scan(&ok); e != nil || !ok || len(d.cards) != 0 {
		t.Fatal(e, ok)
	}
}

func TestCloudSession(t *testing.T) {
	if os.Getenv("DECKTALK_TEST") != "local" {
		t.Skip("requires disposable local postgres")
	}
	t.Setenv("REAL_REVIEWS", "no")
	ctx, cancel := context.WithTimeout(context.Background(), 8*time.Second)
	defer cancel()
	connect := func() *pgx.Conn {
		db, err := pgx.Connect(ctx, "postgresql://127.0.0.1:55123/postgres?sslmode=disable")
		if err != nil {
			t.Fatal(err)
		}
		return db
	}
	db := connect()
	client := connect()
	defer client.Close(context.Background())
	if _, err := db.Exec(ctx, schema+"\n delete from decktalk.slot; listen decktalk_grade;"); err != nil {
		t.Fatal(err)
	}
	r := relay{db, nil}
	done := make(chan error, 1)
	go func() { done <- r.serve(ctx, 1) }()
	defer func() { cancel(); <-done; r.close() }()
	check := func(sql string, want string) {
		var got string
		if err := client.QueryRow(ctx, sql).Scan(&got); err != nil || got != want {
			t.Fatal(err, got, want)
		}
	}
	wait := func(state string) {
		for {
			var value string
			if err := client.QueryRow(ctx, "select decktalk.current_card()->>'state'").Scan(&value); err != nil {
				t.Fatal(err)
			}
			if value == state {
				return
			}
			time.Sleep(20 * time.Millisecond)
		}
	}
	wait("idle")
	for _, grade := range []string{"Good", "Stop"} {
		check("select decktalk.start_review()", "starting")
		wait("ready")
		check("select decktalk.start_review()", "busy or offline")
		check("select decktalk.submit((decktalk.current_card()->>'ticket')::uuid,'"+grade+"')", "queued")
		if grade == "Stop" {
			wait("stopped")
		} else {
			wait("done")
		}
	}
}
