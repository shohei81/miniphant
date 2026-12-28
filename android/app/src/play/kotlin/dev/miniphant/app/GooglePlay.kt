package dev.miniphant.app

/** Google Play brings newer versions, and forbids an app to fetch them itself. */
private object GooglePlay : NewVersions {
    override val page = "https://play.google.com/store/apps/details?id=dev.miniphant.app"
}

@Suppress("UNUSED_PARAMETER")
fun newVersions(app: MiniphantApp): NewVersions = GooglePlay
