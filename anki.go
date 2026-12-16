package main

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"golang.org/x/net/html"
	"net/http"
	"os"
	"regexp"
	"strings"
	"time"
)

type card struct {
	ID               int64 `json:"cardId"`
	Question, Answer string
}
type reviewer interface {
	current(context.Context) (card, error)
	grade(context.Context, card, int) error
}
type demo struct{ cards []card }

func simulation() *demo {
	return &demo{[]card{
		{1, "Which Kubernetes metadata field protects an update against stale writes?", "resourceVersion"},
		{2, "How many votes form a majority in a five-node Raft cluster?", "Three"},
		{3, "What does a Kubernetes finalizer delay?", "Permanent removal of an object until cleanup completes."},
	}}
}
func (d *demo) current(context.Context) (card, error) {
	if len(d.cards) == 0 {
		return card{}, nil
	}
	return d.cards[0], nil
}
func (d *demo) grade(ctx context.Context, c card, e int) error {
	if len(d.cards) == 0 || d.cards[0] != c {
		return changed
	}
	d.cards = d.cards[1:]
	return nil
}

var changed = errors.New("Anki reviewer changed or unavailable")
var sound = regexp.MustCompile("(?i)\\[sound:[^]]+\\]")

func plain(s string) string {
	t := html.NewTokenizer(strings.NewReader(s))
	var b strings.Builder
	hidden := false
	for {
		k := t.Next()
		if k == html.ErrorToken {
			break
		}
		tok := t.Token()
		if k == html.TextToken {
			if !hidden {
				b.WriteString(tok.Data)
			}
			continue
		}
		switch tok.Data {
		case "style", "script":
			hidden = k == html.StartTagToken
		case "hr":
			for _, a := range tok.Attr {
				if a.Key == "id" && a.Val == "answer" {
					b.Reset()
				}
			}
			b.WriteByte(' ')
		case "div", "br", "p", "li", "td":
			b.WriteByte(' ')
		}
	}
	return strings.Join(strings.Fields(sound.ReplaceAllString(b.String(), " ")), " ")
}

type anki struct{ url string }

func (a anki) call(ctx context.Context, action string, params any, dst any) error {
	body, _ := json.Marshal(map[string]any{"action": action, "params": params, "version": 6, "key": os.Getenv("ANKI_KEY")})
	req, err := http.NewRequestWithContext(ctx, "POST", a.url, bytes.NewReader(body))
	if err != nil {
		return err
	}
	req.Header.Set("Content-Type", "application/json")
	client := http.Client{Timeout: 7 * time.Second, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}
	res, err := client.Do(req)
	if err != nil {
		return errors.New("open desktop Anki with AnkiConnect enabled")
	}
	defer res.Body.Close()
	var reply struct {
		Result json.RawMessage
		Error  any
	}
	if res.StatusCode != 200 || json.NewDecoder(res.Body).Decode(&reply) != nil || reply.Error != nil || json.Unmarshal(reply.Result, dst) != nil {
		return errors.New("AnkiConnect failed at " + action)
	}
	return nil
}
func (a anki) button(ctx context.Context, action string, params map[string]any) error {
	var ok bool
	if err := a.call(ctx, action, params, &ok); err != nil {
		return err
	}
	if !ok {
		return changed
	}
	return nil
}
func (a anki) current(ctx context.Context) (card, error) {
	var c *struct {
		card
		Buttons []int
	}
	if err := a.call(ctx, "guiCurrentCard", map[string]any{}, &c); err != nil {
		return card{}, err
	}
	if c == nil {
		return card{}, nil
	}
	c.Question = plain(c.Question)
	c.Answer = plain(c.Answer)
	if c.ID <= 0 || len(c.Buttons) != 4 || c.Question == "" || c.Answer == "" || len(c.Question)+len(c.Answer) > 12000 {
		return card{}, errors.New("use a four-button, text-based deck")
	}
	for i, v := range c.Buttons {
		if v != i+1 {
			return card{}, changed
		}
	}
	return c.card, nil
}
func (a anki) grade(ctx context.Context, expected card, ease int) error {
	for i := 0; i < 2; i++ {
		c, err := a.current(ctx)
		if err != nil || c != expected || c.ID == 0 {
			return changed
		}
		if i == 0 {
			if err = a.button(ctx, "guiShowAnswer", map[string]any{}); err != nil {
				return err
			}
		}
	}
	return a.button(ctx, "guiAnswerCard", map[string]any{"ease": ease})
}
