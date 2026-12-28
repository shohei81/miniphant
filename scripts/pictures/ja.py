"""What is said in story.py, in Japanese, for the listing on Google Play and the
Japanese landing page."""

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
    "Add a line to the changelog": "変更履歴に1行追加して",
    "Seat sold twice": "座席の二重販売",
    "Pool size": "接続プールのサイズ",
    "Previews": "プレビューの作り直し",
    "Nightly copies": "毎晩のコピー",
    "Dark theme": "ダークテーマ",
    "See the new test fail": "新しいテストの失敗を確認",
    "Play a busy evening for a minute": "混雑する夜を1分間再現",
    "Try it without copying": "コピーせずに試す",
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
    r"""**12 are enough**, a few of them to spare; today there are 40. With $\lambda$ requests a second that each hold a connection for $W$ seconds,

$$L = \lambda W = 240 \times 0.035 \approx 8.4$$

are in use at a time, and the measurement agrees:

| | requests/s | time, p95 | in use |
| --- | ---: | ---: | ---: |
| a usual evening | 90 | 48 ms | 3 |
| Friday, 8 pm | 240 | 62 ms | 9 |""":
        r"""**12あれば足ります**。余裕を含めた数で、今は40です。1秒あたり $\lambda$ 件のリクエストが、それぞれ $W$ 秒ずつ接続を使うとすると、

$$L = \lambda W = 240 \times 0.035 \approx 8.4$$

が同時に使われる数です。計測の結果も一致しました。

| | リクエスト/秒 | 時間（p95） | 使用中 |
| --- | ---: | ---: | ---: |
| 普段の夜 | 90 | 48 ms | 3 |
| 金曜の20時 | 240 | 62 ms | 9 |""",
    "The width is one constant, now 640. What is left is to build the previews of all 18,204 photos again, "
    "in the place of the old ones.":
        "幅は定数1つで決まっていたので、640に変えました。残りは、写真18,204枚のプレビューを作り直して置き換える作業です。",
    "It runs at 3 every night, and a copy that fails sends you a notification.":
        "毎晩3時に実行し、コピーに失敗すると通知が届きます。",
}
