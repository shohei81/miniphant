"""What is said in story.py, in Japanese, for the listing on Google Play."""

SAID = {
    "Seat 14C was sold twice last night. Find out how, and make sure it can't happen again.":
        "昨夜、座席14Cが二重に販売されました。原因を調べて、二度と起きないようにしてください。",
    "How many database connections do we need on a busy evening? Measure it, don't guess.":
        "混雑する夜に必要なデータベース接続数を、推測ではなく計測で出してください。",
    "Make the previews 640 pixels wide and build all of them again.":
        "プレビューの幅を640ピクセルにして、すべて作り直してください。",
    "Copy the photos to the NAS every night, and tell me when a copy fails.":
        "写真を毎晩NASにコピーして、失敗したら知らせてください。",
    "Give the pricing page a dark theme.": "料金ページにダークテーマを付けてください。",
    "Seat sold twice": "座席の二重販売",
    "Pool size": "接続プールのサイズ",
    "Previews": "プレビューの作り直し",
    "Nightly copies": "毎晩のコピー",
    "Dark theme": "ダークテーマ",
    "See the new test fail": "新しいテストの失敗を確認",
    "Run all tests": "すべてのテストを実行",
    "Build all previews again": "すべてのプレビューを作り直す",
    """\
Both requests saw the seat as free before either had taken it. Now one statement does both, and only the first can win:

```sql
UPDATE seats SET guest = ${who}
WHERE id = ${seat} AND guest IS NULL
```

The new test has fifty guests ask for 14C at once: **one gets it**, the others hear that it is taken.""":
        """\
2つのリクエストが、どちらも確保する前に「空席」と読んでいました。確認と確保を1つの文にまとめたので、成功するのは最初の1件だけです。

```sql
UPDATE seats SET guest = ${who}
WHERE id = ${seat} AND guest IS NULL
```

新しいテストでは、50人が同時に14Cを申し込みます。**取れるのは1人**で、ほかの人には売り切れと返します。""",
    "The width is one constant, now 640. What is left is to build the previews of all 18,204 photos again, "
    "in the place of the old ones.":
        "幅は定数1つで決まっていたので、640に変えました。残りは、写真18,204枚のプレビューを作り直して置き換える作業です。",
    "It runs at 3 every night, and a copy that fails sends you a notification.":
        "毎晩3時に実行し、コピーに失敗すると通知が届きます。",
}
