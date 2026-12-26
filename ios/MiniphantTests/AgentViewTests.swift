import MphantFFI
import Testing

@testable import Miniphant

struct AgentViewTests {
    private func state(_ input: InputArea?) -> TerminalState {
        TerminalState(cols: 80, rows: 24, typing: .plain, input: input, agent: nil)
    }

    private func area(_ top: UInt16, _ bottom: UInt16, dialog: Bool) -> InputArea {
        InputArea(top: top, bottom: bottom, open: dialog, dialog: dialog)
    }

    @Test func onlyWhatStandsInPlaceOfTheFieldIsADialog() {
        #expect(AgentView.dialog(state(area(20, 23, dialog: false)), lost: false) == nil)
        #expect(AgentView.dialog(state(area(12, 23, dialog: true)), lost: false) == .rows(12...23))
        #expect(AgentView.dialog(state(area(0, 23, dialog: true)), lost: false) == .whole)
        #expect(AgentView.dialog(nil, lost: true) == nil)
    }

    @Test func aFieldGoneForAMomentIsNoDialogYet() {
        #expect(AgentView.dialog(state(nil), lost: false) == nil)
        #expect(AgentView.dialog(state(nil), lost: true) == .whole)
    }

    @Test func theLiveCardShowsTheEndOfWhatIsWritten() {
        func agent(_ writing: RowSpan?) -> AgentField {
            AgentField(text: "", about: [], activity: nil, writing: writing)
        }
        #expect(AgentView.live(agent(RowSpan(top: 3, bottom: 7))) == 3...7)
        #expect(AgentView.live(agent(RowSpan(top: 0, bottom: 20))) == 11...20)
        #expect(AgentView.live(agent(nil)) == nil)
        #expect(AgentView.live(nil) == nil)
    }

    @Test func commandsAreOfferedWhileOneIsWritten() {
        #expect(AgentView.isCommand("/") && AgentView.isCommand("/mod"))
        #expect(!AgentView.isCommand("") && !AgentView.isCommand("a /b"))
        #expect(!AgentView.isCommand("/model opus") && !AgentView.isCommand("/a\nb"))
    }

    @Test func theCommandThatBeginsAsWrittenComesFirst() {
        let commands = ["/compact", "/add-model", "/remodel", "/model", "/mxoxd"].map {
            AgentCommand(name: $0, detail: "")
        }
        #expect(
            AgentView.offers("/MOD", among: commands).map(\.name) == [
                "/model", "/add-model", "/remodel", "/mxoxd",
            ])
        #expect(AgentView.offers("/", among: commands) == commands)
        #expect(AgentView.offers("/zz", among: commands).isEmpty)
    }

    @Test func theLettersWrittenAreMarkedWhereTheyStand() {
        #expect(AgentView.matched("/mod", in: "/remodel") == [0, 3, 4, 5])
        #expect(AgentView.matched("/rvw", in: "/review") == [0, 1, 3, 6])
        #expect(AgentView.matched("/x", in: "/review").isEmpty)
        #expect(AgentView.matched("/", in: "/review") == [0])
    }
}
