use super::*;
pub struct Anki {
    pub url: String,
    pub key: String,
    pub deck: String,
}
impl Anki {
    pub fn call(&self, action: &str, params: Value) -> Result<Value> {
        let res: Value = ureq::AgentBuilder::new()
            .redirects(0)
            .timeout(Duration::from_secs(8))
            .build()
            .post(&self.url)
            .send_json(json!({"action":action,"params":params,"version":6,"key":self.key}))?
            .into_json()?;
        ensure!(
            res.get("error") == Some(&Value::Null) && res.get("result").is_some(),
            "AnkiConnect refused operation"
        );
        Ok(res["result"].clone())
    }
    pub(crate) fn current(&self) -> Result<Value> {
        let c = self.call("guiCurrentCard", json!({}))?;
        if c.is_null() {
            return Ok(c);
        }
        ensure!(
            c["cardId"].is_i64() && c["buttons"] == json!([1, 2, 3, 4]),
            "unsupported card"
        );
        let question = c["question"].as_str().context("missing question")?;
        let answer = c["answer"].as_str().context("missing answer")?;
        ensure!(
            !question.is_empty() && question.len() + answer.len() <= 32768,
            "invalid content"
        );
        Ok(json!({"id":c["cardId"],"question":question,"answer":answer}))
    }
    #[cfg(test)]
    pub fn run(&self, cmd: &str, card: Option<Value>, score: Option<i32>) -> Result<Value> {
        self.run_guarded(cmd, card, score, || Ok(()))
    }
    pub fn run_guarded(
        &self,
        cmd: &str,
        card: Option<Value>,
        score: Option<i32>,
        before_grade: impl FnOnce() -> Result<()>,
    ) -> Result<Value> {
        match cmd {
            "start" => ensure!(
                self.call("guiDeckReview", json!({"name":self.deck}))? == true,
                "deck unavailable"
            ),
            "stop" => {
                self.call("guiDeckBrowser", json!({}))?;
                return Ok(Value::Null);
            }
            "grade" => {
                let old = card.context("missing card")?;
                ensure!(
                    matches!(score, Some(1..=4)) && old["id"].is_i64(),
                    "invalid grade"
                );
                ensure!(self.current()? == old, "stale card");
                ensure!(
                    self.call("guiShowAnswer", json!({}))? == true,
                    "cannot reveal answer"
                );
                ensure!(self.current()? == old, "card moved");
                before_grade()?;
                ensure!(
                    self.call("guiAnswerCard", json!({"ease":score}))? == true,
                    "grade uncertain"
                );
            }
            _ => bail!("unknown command"),
        }
        self.current()
    }
}
