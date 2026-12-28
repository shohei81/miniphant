#!/usr/bin/env python3
"""The story of the pictures for the machine that lives in the app
(crates/mphant-client/src/demo.rs), with what nobody sees in a picture: how it
goes on.

    scripts/pictures/demo.py           writes demo/en.json and demo/ja.json there
    scripts/pictures/demo.py --check   says whether they are those of the story
"""
import importlib
import json
import os
import sys
from pathlib import Path

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
OUT = HERE.parent.parent / "crates/mphant-client/src/demo"

THEMED = """:root {
  color-scheme: light dark;
}
@media (prefers-color-scheme: dark) {
  .price { background: #16181d; color: #e8e8ea; }
}
"""
POOL = "export const pool = new Pool({ max: 40 });\n"
WIDTH = "const PREVIEW_WIDTH: u32 = {};\n"
# Files the agents of the story speak of, which no picture opens: as committed,
# and as they are now.
FILES = {
    "bookings": ({"src/pool.ts": POOL}, {}),
    "photo-index": (
        {"src/preview.rs": WIDTH.format(1280), "Cargo.toml": '[package]\nname = "photo-index"\n'},
        {"src/preview.rs": WIDTH.format(640)},
    ),
    "website": ({"index.html": "<!doctype html>\n<title>Bookings</title>\n"}, {}),
}
# What an agent runs in each folder when it is told something new, and what that prints.
TRIES = {
    "bookings": ("npm test", None),
    "website": ("npm run build", "✓ built in 412ms"),
    "photo-index": ("cargo test", "test result: ok. 31 passed; 0 failed; finished in 0.84s"),
    "backup": ("sh nightly.sh --dry-run", "18204 files, 412 GB, 0 to copy"),
}
BUILT = "    Finished `release` profile in 2.14s\n18204 of 18204 previews, 0 failed"

# What is said here and in no picture: English, Japanese.
WORDS = {
    "machine": ("Demo", "見本"),
    "themed": (
        "The pricing page follows the system now: light by day, dark where the reader chose that. "
        "The colours are in `pricing.css`, and the page builds.",
        "料金ページは端末の設定に合わせて、ライトとダークを切り替えます。色は`pricing.css`にあり、ビルドも通りました。",
    ),
    "build_site": ("Build the site", "サイトをビルド"),
    "built": (
        "All 18,204 previews are 640 pixels wide now, and none failed.",
        "18,204枚のプレビューを、すべて640ピクセルで作り直しました。失敗はありません。",
    ),
    "not_built": (
        "The previews stay as they are. The new width counts from the next photo on.",
        "プレビューはそのままにします。新しい幅は、次に追加する写真から使います。",
    ),
    "try": ("Check that everything works", "動作を確認"),
    "reply": (
        "This is where the agent on your own computer answers. Told this, it would read the code, make the "
        "change, run the checks and tell you what it did:\n\n> {text}\n\nHere nothing was changed: this is a demo "
        "inside the app. Add your computer to have {agent} do it in your own projects.",
        "ここには、自分のパソコンで動くエージェントの返事が表示されます。実際のエージェントは、この指示を受けて"
        "コードを読み、変更し、動作を確認して、結果を報告します。\n\n> {text}\n\nこれはアプリの中の見本なので、"
        "何も変更していません。パソコンを追加すると、自分のプロジェクトで{agent}に頼めます。",
    ),
    "not_tried": (
        "Then I leave it at that and run nothing. Tell me what to do instead.",
        "では、何も実行しません。代わりにすることを教えてください。",
    ),
    "yes": ("Yes", "はい"),
    "always": ("Yes, and don't ask again for: {command}", "はい、今後は確認しない: {command}"),
    "no": ("No, and tell {agent} what to do differently", "いいえ、別の方法を{agent}に伝える"),
    "wants": ("Do you want to proceed?", "実行しますか？"),
    "refused": ("You said no.", "許可されませんでした。"),
    "shell": (
        "This shell is part of the demo. Try: ls, cat README.md, git status, git diff, npm test",
        "これは見本のシェルです。使えるコマンド: ls、cat README.md、git status、git diff、npm test",
    ),
    "clear": ("Start a new conversation", "新しい会話を始める"),
    "compact": ("Summarize the conversation so far and go on", "ここまでの会話を要約して続ける"),
    "review": ("Review the changes of this branch", "このブランチの変更をレビュー"),
    "own": (
        "Add your own computer for that: this machine is a demo inside the app.",
        "自分のパソコンを追加すると使えます。このマシンはアプリの中の見本です。",
    ),
    "asks": ("Answer what it asks first.", "先に、エージェントの質問に回答してください。"),
    "gone": (
        "Choose another session, or start this one again: it has ended.",
        "別のセッションを選ぶか、もう一度始めてください。終了しています。",
    ),
    "missing": ("Choose another one: this is not there.", "別のものを選んでください。見つかりません。"),
    "everyday": ("For everyday work", "普段の作業に"),
    "hard": ("For hard work", "難しい作業に"),
}


def step(one):
    return {"tool": one.tool, "given": one.given, "said": one.said, "seconds": one.seconds, "failed": one.failed}


def written(japanese):
    os.environ["MPHANT_STORY"] = "ja" if japanese else ""
    import story

    story = importlib.reload(story)
    words = {name: said[japanese] for name, said in WORDS.items()}
    folders = []
    for machine in story.FOLDERS.values():
        for name, (then, now) in machine.items():
            more, since = FILES.get(name, ({}, {}))
            command, prints = TRIES[name]
            folders.append({
                "name": name, "branch": story.BRANCH.get(name, "main"), "then": {**then, **more},
                "now": {**now, **since}, "command": command, "prints": prints or story.ALL_PASS,
            })
    sessions = []
    for machine in story.SESSIONS.values():
        for folder, agent, told in machine:
            turn = story.TURNS.get(told)
            one = {"folder": folder, "agent": agent, "told": told}
            if turn:
                one |= {"title": turn.title, "steps": list(map(step, turn.steps)), "answer": turn.answer,
                        "context": turn.context}
                if turn.asks:
                    command, why = turn.asks
                    one["asks"] = {"command": command, "why": why, "prints": BUILT, "yes": words["built"],
                                   "no": words["not_built"]}
            elif told:
                css = story.FOLDERS["mac-mini"][folder][0]["pricing.css"]
                one |= {"title": story.CODEX, "context": 12_000, "answer": words["themed"], "works": True, "steps": [
                    step(story.Step("Read", {"file_path": "pricing.css"}, css, 1.0)),
                    step(story.Step("Edit", {"file_path": "pricing.css", "old_string": css, "new_string": THEMED},
                                    "The file was updated.", 25.0)),
                    step(story.Step("Bash", {"command": TRIES[folder][0], "description": words["build_site"]},
                                    TRIES[folder][1], 8.0)),
                ]}
            sessions.append(one)
    return json.dumps({"words": words, "folders": folders, "sessions": sessions, "runs": story.RUNS},
                      ensure_ascii=False, indent=1) + "\n"


def main():
    check = sys.argv[1:] == ["--check"]
    for name, japanese in (("en", False), ("ja", True)):
        place, text = OUT / f"{name}.json", written(japanese)
        if not check:
            place.parent.mkdir(exist_ok=True)
            place.write_text(text, encoding="utf-8")
        elif not place.exists() or place.read_text(encoding="utf-8") != text:
            raise SystemExit(f"{place.name} is not the story any more: run scripts/pictures/demo.py")


if __name__ == "__main__":
    main()
