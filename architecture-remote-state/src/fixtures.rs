//! Inert string inputs from RemoteStateEarlyFeedbackPolicyTests.

pub const REMOTE: &str = r#"class RemoteDependentTests
{
    void ReadsMovingBase()
    {
        var checkout = TestRepositoryLayout.FindRoot();
        var repository = new GitRepositoryGateway(checkout);
        repository.ReadRevision("origin/dev");
    }
}"#;

pub const DYNAMIC: &str = r#"class DynamicRevisionTests
{
    void ReadsUnknownRevision(string revision)
    {
        var checkout = TestRepositoryLayout.FindRoot();
        new GitRepositoryGateway(checkout).ReadRevision(revision);
    }
}"#;

pub const COMPOSED: &str = r#"class EquivalentRemoteTests
{
    void ReadsEquivalentRemote()
    {
        const string remoteNamespace = "refs/remotes/";
        const string revision = remoteNamespace + "upstream/dev";
        var checkout = TestRepositoryLayout.FindRoot();
        new GitRepositoryGateway(checkout).ReadRevision(revision);
    }
}"#;

pub const REVISION: &str = r#"class OtherRevisionTests
{
    void ReadsOtherRevision()
    {
        var checkout = TestRepositoryLayout.FindRoot();
        new GitRepositoryGateway(checkout).ReadRevision("{{revision}}");
    }
}"#;

pub const FETCH: &str = r#"class FetchTests
{
    void FetchesMovingBase()
    {
        var checkout = TestRepositoryLayout.FindRoot();
        ReviewRegressionTests.RunGit(checkout, "fetch", "origin", "dev");
    }
}"#;

pub const BOUNDED: &str = r#"class ProcessFetchTests
{
    void FetchesMovingBase()
    {
        var checkout = TestRepositoryLayout.FindRoot();
        BoundedProcessRunner.Run("git", ["fetch", "origin", "dev"], checkout);
    }
}"#;

pub const UNKNOWN: &str = r#"class ProcessGitTests
{
    void ReadsUnknownRevision(string[] arguments)
    {
        var checkout = TestRepositoryLayout.FindRoot();
        BoundedProcessRunner.Run("git", arguments, checkout);
    }
}"#;

pub const FIXTURE_PROCESS: &str = r#"class FixtureProcessFetchTests
{
    void FetchesFixtureRemote()
    {
        using var fixture = new TemporaryDirectory();
        BoundedProcessRunner.Run("git", ["fetch", "origin", "dev"], fixture.Path);
    }
}"#;

pub const START: &str = r#"class ProcessStartInfoFetchTests
{
    void FetchesMovingBase()
    {
        var checkout = TestRepositoryLayout.FindRoot();
        var startInfo = new ProcessStartInfo("git") { WorkingDirectory = checkout };
        startInfo.ArgumentList.Add("fetch");
        Process.Start(startInfo);
    }
}"#;

pub const LIVE: &str = r#"class RemoteApiTests
{
    void QueriesLiveRepository()
    {
        var client = new HttpClient();
        client.GetStringAsync("https://api.github.com/repos/example/project");
    }
}"#;

pub const LOOPBACK: &str = r#"class LoopbackApiTests
{
    void QueriesFixture()
    {
        var client = new HttpClient();
        client.GetStringAsync("http://127.0.0.1:8080/fixture");
    }
}"#;

pub const FIXTURE: &str = r#"class FixtureRepositoryTests
{
    void ReadsFixtureRemote()
    {
        using var fixture = new TemporaryDirectory();
        new GitRepositoryGateway(fixture.Path).ReadRevision("origin/dev");
        ReviewRegressionTests.RunGit(fixture.Path, "fetch", "origin", "dev");
    }
}"#;

pub const WORKING_TREE: &str = r#"class WorkingTreeTests
{
    void ReadsCheckout()
    {
        var checkout = TestRepositoryLayout.FindRoot();
        var repository = new GitRepositoryGateway(checkout);
        repository.ReadCurrent();
        repository.ReadRevision("HEAD");
        repository.ReadRevision("HEAD^1");
    }
}"#;
