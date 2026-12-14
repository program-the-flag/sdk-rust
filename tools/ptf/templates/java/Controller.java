// Edit your strategy here. The runner handles readiness, pacing and reconnects.
// From the SDK checkout, run ./gradlew play bot test ../my-bot/bot.toml after edits.
import game.programtheflag.BotRunner;
import game.programtheflag.Protocol;
import java.util.List;

public final class Controller implements BotRunner.Strategy {
    // The first lobby calls setup directly. Later matches call onReset(MATCH) before setup.
    // A field reset calls onReset(ROUND) without another setup or restarting the clock.
    @Override
    public void onReset(BotRunner.ResetReason reason, BotRunner.Context context) {
        // Clear round memory here. Clear match memory only when reason == BotRunner.ResetReason.MATCH.
    }

    public static void main(String[] args) throws Exception {
        BotRunner.run(new Controller());
    }

    // The default setup(state, context) sends the team name in the lobby.
    // inputs runs only during play. Pauses freeze the clock and score breaks count.
    // Calls can skip ticks. For a timed opening, check context.elapsedSeconds() < 3 in each call.
    @Override
    public List<Protocol.UnitInput> inputs(Protocol.StateSnapshot state, BotRunner.Context context) {
        // Return one command per free unit on every call, even while waiting.
        // Set all three axes to zero for neutral units. An empty list skips the entire send.
        return state.units().stream()
                .filter(unit -> unit.teamId().equals(context.teamId()) && !unit.jailed())
                .map(unit -> new Protocol.UnitInput(unit.id(), 1, 0, 0))
                .toList();
    }
}
