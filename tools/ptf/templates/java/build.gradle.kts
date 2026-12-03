plugins { application }
repositories { mavenCentral() }
java { toolchain { languageVersion.set(JavaLanguageVersion.of(21)) } }
dependencies { implementation("game.programtheflag:program-the-flag-java-sdk:0.1.0") }
application {
    mainClass.set("Controller")
    applicationName = "ptf-bot"
}
