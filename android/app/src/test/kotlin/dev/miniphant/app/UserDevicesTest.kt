package dev.miniphant.app

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.mphant_ffi.CircleDevice
import uniffi.mphant_ffi.CircleInterface
import uniffi.mphant_ffi.CircleMachine
import uniffi.mphant_ffi.CircleSink
import uniffi.mphant_ffi.DeviceKind
import uniffi.mphant_ffi.Enrolled
import uniffi.mphant_ffi.Hub
import uniffi.mphant_ffi.Joining
import uniffi.mphant_ffi.Newcomer
import uniffi.mphant_ffi.OwnDevice
import uniffi.mphant_ffi.Sharing

class UserDevicesTest {
    private val store = object : DevicesStore {
        override var circle: String? = null
        override var news = emptyList<News>()
    }

    /** The phone's logins, by hub. */
    private val logins = linkedMapOf("home" to "login-home")
    private val machines = object : UserDevices.Machines {
        override val hubs get() = logins.keys

        override fun nameOf(hub: String) = hub.takeIf { it in logins }

        override fun keep(machine: Enrolled) {
            logins[machine.machineId] = machine.login
        }

        override fun drop(hubs: List<String>) {
            logins -= hubs.toSet()
        }
    }
    private val core = Core()
    private var yours = start()
    private val state get() = yours.state.value

    /** The app as it starts, with what was kept. */
    private fun start() = UserDevices(store, machines, CoroutineScope(Dispatchers.Unconfined)) { saved, sink ->
        core.saved = saved
        core.sink = sink
        core
    }

    private fun enrolled(hub: String, login: String = "login-$hub") = Enrolled(login, hub, hub, "phone", true)

    private fun joining(hub: String) = Joining(1u, hub, "mac", emptyList(), listOf(hub), emptyList(), listOf("home"))

    @Test
    fun what_the_core_keeps_is_there_at_the_next_start() {
        core.sink.save("first")
        core.sink.save("second")
        yours = start()
        assertEquals("second", core.saved)
    }

    @Test
    fun a_machine_that_came_is_kept_and_told_of_until_the_user_has_seen_it() {
        core.sink.came(enrolled("studio"), "mac")
        assertEquals("login-studio", logins["studio"])

        yours = start()
        val told = state.untold.single()
        assertEquals(listOf(News.Added("studio", "studio", "mac")), told)

        yours.told(told)
        yours = start()
        assertEquals(emptyList<List<News>>(), state.untold)
    }

    @Test
    fun a_new_login_for_a_machine_the_phone_has_is_no_news() {
        core.sink.came(enrolled("home", "anew"), "mac")
        assertEquals("anew", logins["home"])
        assertEquals(emptyList<List<News>>(), state.untold)
    }

    @Test
    fun a_machine_that_is_gone_takes_its_login_and_what_waited_about_it_along() {
        core.sink.came(enrolled("studio"), "mac")
        core.sink.asksToJoin(joining("studio"))
        core.sink.gone(listOf("studio"))
        assertEquals(setOf("home"), logins.keys)
        assertEquals(emptyList<News>(), store.news)
        assertEquals(emptyList<Joining>(), state.joining)
    }

    @Test
    fun a_machine_taken_off_this_phone_is_not_wanted_back() {
        core.sink.came(enrolled("studio"), "mac")
        machines.drop(listOf("studio"))
        yours.forget("studio")
        assertEquals(listOf("forgetMachine studio"), core.told)
        assertEquals(emptyList<News>(), store.news)
    }

    @Test
    fun a_phone_that_was_removed_says_so_once_and_asks_nothing_more() {
        yours.added("home")
        core.sink.gone(listOf("home"))
        yours.added("server")
        core.sink.removed("mac")
        assertEquals(listOf<News>(News.Removed("mac")), store.news)
        yours.told(state.untold.single())
        assertEquals(emptyList<News>(), store.news)
    }

    @Test
    fun a_phone_that_joined_again_is_not_called_removed_any_more() {
        core.others = emptyList()
        core.sink.removed("mac")
        core.sink.changed()
        assertEquals(listOf<News>(News.Removed("mac")), store.news)

        core.others = listOf(mac)
        core.sink.changed()
        assertEquals(emptyList<News>(), store.news)
    }

    @Test
    fun a_machine_that_shut_the_phone_out_says_why_until_it_lets_it_in() {
        core.sink.shutOut("home", "thief")
        yours.told(state.untold.single())
        yours = start()
        assertEquals(emptyList<List<News>>(), state.untold)
        assertEquals("thief", state.shutOut("home")?.by)

        yours.letIn("home")
        assertNull(state.shutOut("home"))
    }

    @Test
    fun a_machine_that_never_let_the_phone_in_is_named_by_the_others() {
        core.shared += CircleMachine("studio", "Studio", "mac", false)
        core.sink.shutOut("studio", null)
        val told = state.untold.single()
        assertEquals(listOf(News.ShutOut("studio", "Studio", null)), told)
        yours.told(told)
        assertEquals(emptyList<News>(), store.news)
    }

    @Test
    fun whether_the_others_get_a_machine_is_asked_once_it_can_be_given_also_after_a_new_start() {
        yours.added("home")
        assertNull(state.unasked)

        core.gives += "home"
        yours = start()
        assertEquals("home", state.unasked?.first)

        runBlocking { yours.share("home") }
        assertEquals("share home", core.told.last())
        assertNull(state.unasked)
    }

    @Test
    fun a_machine_kept_here_or_shared_by_another_is_not_asked_about() {
        core.gives += "home"
        yours.added("home")
        yours.keepHere("home")
        assertEquals("keepHere home", core.told.last())
        assertEquals(emptyList<News>(), store.news)

        yours.added("home")
        core.shared += CircleMachine("home", "home", "mac", true)
        core.sink.changed()
        assertEquals(emptyList<News>(), store.news)
    }

    @Test
    fun the_question_whether_to_join_is_answered_once() {
        core.sink.asksToJoin(joining("home"))
        yours.join(state.joining.single())
        assertEquals(listOf("join 1"), core.told)
        assertEquals(emptyList<Joining>(), state.joining)
    }
}

private val mac = CircleDevice("1", "mac", DeviceKind.COMPUTER, false, null, null, null, "info")

/** The client core, which does nothing and says what it was told. */
private class Core : CircleInterface {
    lateinit var sink: CircleSink
    var saved: String? = null
    val told = ArrayList<String>()
    val shared = ArrayList<CircleMachine>()
    val gives = HashSet<String>()
    var others = listOf(mac)

    override fun devices() = others

    override fun machines() = shared.toList()

    override fun sharing(machineId: String) = Sharing(listOf(mac), false).takeIf { machineId in gives }

    override suspend fun share(machineId: String) {
        told += "share $machineId"
    }

    override fun keepHere(machineId: String) {
        told += "keepHere $machineId"
    }

    override fun forgetMachine(machineId: String) {
        told += "forgetMachine $machineId"
    }

    override fun removeMachine(machineId: String) {
        told += "removeMachine $machineId"
    }

    override fun removeDevice(deviceId: String, keep: List<String>, itsMachine: Boolean) {
        told += "removeDevice $deviceId"
    }

    override fun goesWith(deviceId: String) = emptyList<CircleDevice>()

    override fun join(number: ULong) {
        told += "join $number"
    }

    override fun decline(number: ULong) {
        told += "decline $number"
    }

    override suspend fun leave() = Unit

    override fun attach(hub: Hub) = Unit

    override fun setOwn(own: OwnDevice) = Unit

    override fun asks(hub: Hub, ticket: ULong): Newcomer? = null

    override suspend fun joins(hub: Hub, ticket: ULong) = Unit

    override suspend fun letsIn(hub: Hub, ask: ULong) = Unit

    override suspend fun startOver(hub: Hub) = Unit
}
