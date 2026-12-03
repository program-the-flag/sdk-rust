import game.programtheflag.BotRunner;
import game.programtheflag.Protocol;

public final class Controller {
    public static void main(String[] args) throws Exception {
        BotRunner.run((state, context) -> state.units().stream()
                .filter(unit -> unit.teamId().equals(context.teamId()) && !unit.jailed())
                .map(unit -> new Protocol.UnitInput(unit.id(), 1, 0, 0))
                .toList());
    }
}
