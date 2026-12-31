# The decisions service on an EC2 instance

**None of this has been run.** It is written from the service's documented
behaviour (the repository's `README.md`, section "Decisions service") and
from AWS, Ubuntu and Caddy as they were known when it was written. Rehearse
it once, start to end, including [restore.md](restore.md), before the team
is let in. Fix this folder where the rehearsal shows it is wrong.

Everything needed to set the machine up from a fresh system is in this
folder, so nothing about it lives only in someone's head.

## The shape of it

```
browser, app, decide
   |  https://decisions.example.org  (ports 80 and 443 only)
   v
Caddy  ------  certificate from Let's Encrypt, renewed by itself
   |  http://127.0.0.1:8080  (loopback only)
   v
container ghcr.io/dashpay/decisions-service:stable
   |  read-only, no capabilities, uid 65532
   v
/var/lib/decisions/decisions.sqlite3  (the instance's own EBS volume)
```

- One small instance: Ubuntu 24.04 LTS on arm64 (Graviton), such as a
  `t4g.small`, with one encrypted gp3 EBS volume, an Elastic IP and a DNS
  name.
- No SSH. A shell is opened through AWS Session Manager, with your AWS
  sign-in.
- Deploys are pulled. CI publishes the image; the instance looks for a new
  one every five minutes. CI holds no credential for this machine.
- The sign-in App's client secret, the Slack app's bot token when nudges
  are on, and the team's Google client's secret when there is one, are
  read from the parameter store at each start, through the instance's
  role, into memory.
- Every night an encrypted copy of the database goes to S3. The instance
  holds only the public key it encrypts to.
- Security updates install themselves and restart the machine at 04:30
  UTC when one needs it.

## Why Ubuntu 24.04 LTS

- Its `unattended-upgrades` installs security updates and restarts at a
  set hour, with one small configuration file.
- Canonical's images for EC2 carry the Session Manager agent.
- Docker and `age` are packages in Ubuntu's own archive, so their security
  fixes come the same way. Caddy has its own apt repository for it.
- Amazon Linux 2023 was the other choice. It carries the agent and the AWS
  command line, but it has no package for Caddy or `age`, and its updates
  are locked to a release version, so staying current by itself takes
  extra work.
- arm64 because Graviton instances cost less for the same size, and the
  image is built for arm64 only: an amd64 instance cannot run it.

## Files

| File | What it is |
| --- | --- |
| `user-data.sh` | Sets the machine up from a fresh system; safe to run again |
| `Caddyfile` | HTTPS in front of the container |
| `systemd/decisions.service` | Runs the container |
| `systemd/decisions-pull.service`, `.timer` | Pulls the image every five minutes; restarts only when it changed |
| `systemd/decisions-backup.service`, `.timer` | The nightly encrypted copy to S3 |
| `bin/decisions-fetch-secret` | Reads the client secret, Slack's token and the Google client's secret into memory before each start |
| `bin/decisions-pull` | What the pull timer runs |
| `bin/decisions-backup` | What the backup timer runs |
| `iam-policy.json` | The instance role's only permissions |
| `iam-trust-policy.json` | Lets EC2 use the role |
| `security-group.json` | The firewall, as a CloudFormation template |
| `restore.md` | How to put a backup back |

`user-data.sh` does not carry copies of the other files. It fetches this
folder from GitHub at the commit you give it (`DEPLOY_REF`), so the
machine runs exactly what was reviewed.

## What you create by hand first

1. **The AWS account and region.** Everything below goes in one region.

2. **The S3 bucket for backups** (`EXAMPLE_BUCKET` in these files).
   - Block all public access, and keep the default encryption.
   - Turn versioning on.
   - A lifecycle rule for the prefix `decisions/`: expire objects after 90
     days, delete noncurrent versions after 30 days, and abort incomplete
     multipart uploads after 7 days.
   - A second rule for `restore/`: expire objects after 1 day.

3. **The backup key pair**, on your own computer:

   ```sh
   age-keygen -o decisions-backup-key.txt
   ```

   It prints the public key (`age1...`). Keep the file outside AWS, for
   example in a password manager and on one offline copy. Without it no
   backup can be read. Never put it on the instance.

4. **The sign-in GitHub App**, in the `dashpay` organisation (this needs an
   organisation owner). It has **no permissions at all**. Its callback URL
   is `https://decisions.example.org/auth/callback`, exactly. The
   repository's `README.md`, section "Decisions service", has what the
   service needs from it. Make a client secret and note the client id
   (not the numeric App id).

5. **Two parameters** in the parameter store:

   | Name | Type | Value |
   | --- | --- | --- |
   | `/decisions/signin-client-secret` | SecureString (the default `aws/ssm` key) | The App's client secret |
   | `/decisions/backup-age-recipient` | String | The `age1...` public key |

   Enter the secret in the console, not on a command line. A third,
   `/decisions/slack-bot-token`, is only for Slack nudges: see "Slack
   nudges" below. A fourth, `/decisions/google-client-secret`, is only
   for reading meetings from Google Meet: see the section of that name
   below.

6. **The instance role.** Create a role for EC2 with
   [iam-trust-policy.json](iam-trust-policy.json), and give it
   [iam-policy.json](iam-policy.json) as its only policy, with `REGION`,
   `ACCOUNT_ID` and `EXAMPLE_BUCKET` filled in. It may read the three
   parameters, write objects under `decisions/` in the bucket, and keep a
   Session Manager shell open. Nothing else: it cannot read, list or delete
   backups. Do not attach `AmazonSSMManagedInstanceCore` instead: that
   policy also lets the instance read every parameter in the account. If
   you use your own KMS key for the parameter, add `kms:Decrypt` on that
   key.

7. **The security group**, from
   [security-group.json](security-group.json) as a CloudFormation stack
   (it asks for the VPC), or by hand with the same rules:

   | Direction | Port | To or from | Why |
   | --- | --- | --- | --- |
   | In | 443 | anywhere | The service |
   | In | 80 | anywhere | Certificate challenges and the redirect to HTTPS |
   | Out | 443 | anywhere | The image registry, AWS, Let's Encrypt, packages |
   | Out | 80 | anywhere | Ubuntu's package mirrors (their packages are signed) |

   No port 22. Time comes from Amazon's time service and DNS from the
   VPC's resolver, which need no rule.

8. **An Elastic IP**, and a DNS **A record** for the name pointing at it.

9. **The image package.** After the first release (see "How a deploy
   happens"), open the package `decisions-service` in the `dashpay`
   organisation on GitHub and make it public, so the instance can pull it
   without a login. The image holds no secret. Check that it is linked to
   the `pr-status-viewer` repository.

## Launch the instance

1. Copy `user-data.sh` and fill in the settings at its top: `DOMAIN`,
   `AWS_REGION`, `SIGNIN_CLIENT_ID`, `BACKUP_BUCKET` and `DEPLOY_REF` (the
   full commit id of this repository to install from). The parameter names
   and `IMAGE` have working defaults; `SLACK_TOKEN_PARAMETER` is empty, so
   Slack nudges are off, and `GOOGLE_CLIENT_ID` is empty, so no Google
   client is handed out. It refuses to run with a placeholder left in.
2. Launch:
   - The image: Ubuntu Server 24.04 LTS for arm64, published by Canonical.
     AWS keeps its current id in the public parameter
     `/aws/service/canonical/ubuntu/server/24.04/stable/current/arm64/hvm/ebs-gp3/ami-id`.
   - Type `t4g.small`. Root volume gp3, 20 GiB, encrypted.
   - The instance role and the security group from above.
   - No key pair.
   - Metadata: IMDSv2 required, hop limit 1. The hop limit keeps the
     containers from reaching the instance's role.
   - User data: your filled-in `user-data.sh`.
3. Attach the Elastic IP.
4. In Data Lifecycle Manager, add a daily snapshot of the volume, keeping
   seven. This is the second safety beside the nightly copy.
5. Open a shell and watch the setup finish:

   ```sh
   aws ssm start-session --target <instance id>
   sudo tail -f /var/log/cloud-init-output.log
   ```

   It ends with "The service answers" and "Done". If it stops with an
   error, fix the cause and run it again:
   `sudo /var/lib/cloud/instance/scripts/part-001`.

## Add the first person

In a Session Manager shell:

```sh
sudo docker exec decisions decisions-service person add <github login> --admin
sudo docker exec decisions decisions-service person list
```

Then that person signs in at `https://decisions.example.org` and adds the
others from the page, or with `person add <login>` as above.

Mark each DCG team member with `person add <login> --dcg true`. Only they,
its decider, whoever filed it and any colleague involved can read a
restricted decision (`S-`), and
nobody is marked until you do it, admins included.

## Device tokens

A device token lets the PR Status app or the `decide` tool in. Each
person makes their own after signing in, under Devices on the service's
page. An admin can also make one in a shell:

```sh
# For the PR Status app on a computer or phone.
sudo docker exec decisions decisions-service device create --login <login> --name "<computer>"
# For the decide tool: an agent token, which can file decisions and never answer one.
sudo docker exec decisions decisions-service device create --login <login> --name "decide on <computer>" --agent
# For another tool of the team's that reads the feed (docs/feed.md): it reads
# the feed and nothing else. The login must be an admin's.
sudo docker exec decisions decisions-service device create --login <admin-login> --name "Roadmap tool" --feed
```

The token is printed once, on its own line. The app's token goes straight
into its Decisions settings (with the address
`https://decisions.example.org`), which keep it in the keychain. The agent
token goes to `decide setup`. Do not save a token anywhere else, or leave
it in a chat. `device list` and `device revoke <id>` manage them.

## Slack nudges (optional)

The service can send each person a direct message in Slack when an
expectation or a question lands on them, and as its date nears and
passes. It is off until it has a bot token. The repository's `README.md`,
"Slack nudges", says what a nudge holds and how people link their
accounts.

1. A workspace admin creates a Slack app in the team's workspace, with the
   bot token scopes `chat:write` and `im:write` and nothing else, and
   installs it. Copy its bot token (`xoxb-...`).
2. Put the token in the parameter store as `/decisions/slack-bot-token`, a
   SecureString, in the console.
3. Let the instance role read it. [iam-policy.json](iam-policy.json)
   names `/decisions/slack-bot-token`; a role made before nudges existed
   needs that line added. With another parameter name, change both.
4. Set `SLACK_TOKEN_PARAMETER=/decisions/slack-bot-token` at the top of
   `user-data.sh` on the instance, and run it again:

   ```sh
   sudoedit /var/lib/cloud/instance/scripts/part-001
   sudo /var/lib/cloud/instance/scripts/part-001
   ```

   Set it in the file, not only on the command line: a run without it
   turns nudges off again. `SLACK_DETAIL=brief` leaves the words of
   expectations and questions out of each message; `full` (the default)
   puts them in. Its log says whether nudges are on.
5. People link their own Slack accounts in PR Status or on the page
   (Decisions settings, "Slack nudges"). An admin can link one for them:

   ```sh
   sudo docker exec decisions decisions-service nudge link <github login> <slack member id>
   sudo docker exec decisions decisions-service nudge list
   ```

`journalctl -u decisions` has one line per nudge: its key and how it
ended, never the message or the token. When the token cannot be read the
service still starts, without nudges, and the journal says why. To change
the token, update the parameter, then `sudo systemctl restart decisions`.
To turn nudges off for everyone, empty `SLACK_TOKEN_PARAMETER` at the top
of `part-001` and run it again.

## Reading meetings from Google Meet (optional)

PR Status can read the meetings a person organizes from Google Meet (the
repository's `README.md`, "Google Meet"). It signs them in to Google as
the team's Google OAuth client. That client is set once, here, and the
service hands it to each person's own app: nobody copies it into a file on
their own computer, and it is changed in one place.

1. A Workspace admin creates the client as the repository's `README.md`
   describes ("Setting up the Google client"): an Internal, Desktop app
   OAuth client. Copy its client id and its client secret.
2. Put the client secret in the parameter store as
   `/decisions/google-client-secret`, a SecureString, in the console.
3. Let the instance role read it. [iam-policy.json](iam-policy.json)
   names `/decisions/google-client-secret`; a role made before this
   existed needs that line added. With another parameter name, change
   both.
4. Set `GOOGLE_CLIENT_ID=<the client id>` and
   `GOOGLE_SECRET_PARAMETER=/decisions/google-client-secret` at the top of
   `user-data.sh` on the instance, and run it again, as for Slack above.
   The client id is not a secret. Its log says whether a Google client is
   handed out. An instance set up from a `user-data.sh` older than these
   settings has none of them in its `part-001`: put this version of the
   script there first, with the instance's own settings filled in and
   `DEPLOY_REF` set to a commit of this repository that has these
   settings. The unit and `decisions-fetch-secret` are installed from
   that commit, and older ones do not mount the secret's file: with
   `GOOGLE_CLIENT_ID` set and an older `DEPLOY_REF`, the service does not
   start.

The client is handed only to a person's own device: not to a browser
session, an agent's token or a feed token. `journalctl -u decisions` says
at start whether there is one, never what it is. When the secret cannot
be read the service still starts and hands the client out without it;
Google then refuses the sign-in, and the journal says why. To change the
client's secret, update the parameter, then
`sudo systemctl restart decisions`. To change the client itself, set the
new id at the top of `part-001` and run it again. An app picks either up
the next time it asks, which it does at most every ten minutes; one that
cannot reach the service goes on with the client it was last handed for up
to a day. After a change of client each person signs
out of Google and in again in Settings: a sign-in belongs to the client it
was made with. To hand out none, empty both settings and run `part-001`
again; an app then shows that Google Meet is not set up, and still offers
"Sign out of Google" to whoever was signed in.

## How a deploy happens

The service is released with PR Status, under the same version.

1. Make a PR Status release (the repository's `README.md`, "Continuous
   integration and releases"): set the version, merge, push the tag
   `v0.2.0`, and publish the draft release it makes.
2. Publishing the release starts
   `.github/workflows/decisions-service-image.yml`, which builds the page
   and the image for arm64 and publishes `:0.2.0` and `:stable`.
   A prerelease publishes nothing.
3. Within about five minutes the instance pulls `stable`, sees a new image,
   and restarts the container. That takes a few seconds; open apps
   reconnect their stream.

To see what it did: `journalctl -u decisions-pull --since -1h`.

## Roll back

Either way, the instance picks it up within five minutes.

- **For everyone:** run the image workflow by hand ("Run workflow") on the
  older release's tag, such as `v0.1.0`. It publishes that version
  as `stable` again.
- **On this instance only:** pin the image, and start a pull at once:

  ```sh
  sudo sed -i 's|^IMAGE=.*|IMAGE=ghcr.io/dashpay/decisions-service:0.1.0|' /etc/decisions/deploy.env
  sudo systemctl start decisions-pull.service
  ```

  Put `:stable` back the same way to follow releases again. Running
  `user-data.sh` again also sets `IMAGE` back to what it says.

An older version may not open a database that a newer one has already
changed. If it does not start, restore the backup from before the upgrade
([restore.md](restore.md)).

## Check it from outside

```sh
curl -fsS https://decisions.example.org/api/v1/health
```

It answers without a sign-in, with whether the database is reachable, the
service's version and the version of its contract. Nothing else answers
without one.

## What to watch

- **An outside check** on `https://decisions.example.org/api/v1/health`
  every few minutes, emailing you when it fails twice in a row. Any uptime
  service will do, or a Route 53 health check with a CloudWatch alarm. It
  also catches an expired certificate.
- **Backups:** the newest object under `s3://EXAMPLE_BUCKET/decisions/`
  should be less than two days old. On the instance:
  `systemctl status decisions-backup.service`.
- **Failed units:** `systemctl --failed` should list nothing.
- **Disk:** `df -h /`.

## Logs

| What | Command |
| --- | --- |
| The service (it logs no token, cookie or secret) | `journalctl -u decisions` |
| Caddy, with one line per request, filtered | `journalctl -u caddy` |
| Deploys | `journalctl -u decisions-pull` |
| Backups | `journalctl -u decisions-backup` |
| Updates and restarts | `/var/log/unattended-upgrades/` |
| The setup | `/var/log/cloud-init-output.log` |

## Change a setting

Run `user-data.sh` again with the new value in the environment; it wins
over the value in the file:

```sh
sudo SIGNIN_CLIENT_ID=<new id> /var/lib/cloud/instance/scripts/part-001
sudo DEPLOY_REF=<newer commit> /var/lib/cloud/instance/scripts/part-001
```

To change the client secret, Slack's token or the Google client's secret, update the parameter, then
`sudo systemctl restart decisions`: the secrets are read at each start.

## Limits to know

- The nightly copy and its encrypted twin are made in `/run`, which is in
  memory and a tenth of it by default: about 200 MB on a `t4g.small`. That
  is plenty while the database stays under about 80 MB.
- Caddy does not rate-limit; the service limits sign-ins and filings
  itself.
- The first boot needs GitHub (the deploy files and the image), Caddy's
  repository and Ubuntu's mirrors.
- EC2 takes at most 16,384 bytes of user data, and `user-data.sh` is
  15,940 as it stands: about 440 are left for the settings you fill in.
  Before adding to the script, take something out of it.

## What has been checked

The scripts pass `bash -n` and `shellcheck`, and the JSON files parse.
Nothing here has been started: not `caddy validate`, not
`systemd-analyze verify`, not a launch. Those happen in the rehearsal.
