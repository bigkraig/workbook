import SwiftUI

/// Settings → People: who may use this Workbook. Owners (set on the server)
/// always can; everyone else only while they are on this list.
struct PeopleView: View {
    let me: Me
    @Environment(AppSettings.self) private var settings
    @State private var people: People?
    @State private var problem: String?
    @State private var email = ""
    @State private var note = ""
    @State private var working = false
    @State private var removing: Invitation?

    private var api: API { API(settings: settings) }

    var body: some View {
        Form {
            Section {
                TextField("name@example.com", text: $email)
                    .keyboardType(.emailAddress)
                    .textContentType(.emailAddress)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                TextField("Who is this? (optional)", text: $note)
                Button("Invite") { Task { await invite() } }
                    .disabled(working || !email.contains("@"))
            } header: {
                Text("Invite someone")
            } footer: {
                Text("They get in the next time they sign in with Apple using this address. Have them choose Share My Email; with Hide My Email, Apple gives a private address instead, and that one has to be invited.")
            }

            if let problem {
                Section { Text(problem).foregroundStyle(.red) }
            }

            Section("Who has access") {
                if let people {
                    ForEach(people.owners, id: \.self) { owner in
                        row(owner, detail: owner == me.email ? "Always has access · you" : "Always has access", badge: "Owner")
                    }
                    ForEach(people.invitations) { invitation in
                        row(invitation.email + (invitation.note.map { " · \($0)" } ?? ""),
                            detail: detail(invitation),
                            badge: invitation.acceptedAt == nil ? "Invited" : "Joined")
                            .swipeActions {
                                Button(invitation.acceptedAt == nil ? "Withdraw" : "Remove", role: .destructive) {
                                    removing = invitation
                                }
                            }
                    }
                    if people.invitations.isEmpty {
                        Text("Nobody else has been invited yet.").foregroundStyle(.secondary)
                    }
                } else if problem == nil {
                    ProgressView()
                }
            }
        }
        .navigationTitle("People")
        .navigationBarTitleDisplayMode(.inline)
        .task { await load() }
        .refreshable { await load() }
        .confirmationDialog(
            removing.map { $0.acceptedAt == nil ? "Withdraw the invitation for \($0.email)?" : "Take away \($0.email)'s access?" } ?? "",
            isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
            titleVisibility: .visible
        ) {
            Button(removing?.acceptedAt == nil ? "Withdraw" : "Remove", role: .destructive) {
                if let invitation = removing { Task { await remove(invitation) } }
            }
        } message: {
            if removing?.acceptedAt != nil { Text("They lose access to the manuals at once.") }
        }
    }

    private func row(_ title: String, detail: String, badge: String) -> some View {
        HStack {
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                Text(detail).font(.footnote).foregroundStyle(.secondary)
            }
            Spacer()
            Text(badge.uppercased())
                .font(.caption2.weight(.semibold))
                .foregroundStyle(.secondary)
        }
    }

    private func detail(_ invitation: Invitation) -> String {
        let invited = "Invited " + day(invitation.createdAt)
        guard let accepted = invitation.acceptedAt else { return invited + " · hasn't signed in yet" }
        return invited + " · first signed in " + day(accepted)
    }

    private func day(_ seconds: Double) -> String {
        Date(timeIntervalSince1970: seconds).formatted(date: .abbreviated, time: .omitted)
    }

    private func load() async {
        do {
            people = try await api.people()
            problem = nil
        } catch { problem = error.localizedDescription }
    }

    private func invite() async {
        working = true
        defer { working = false }
        do {
            try await api.invite(email: email.trimmingCharacters(in: .whitespaces),
                                 note: note.trimmingCharacters(in: .whitespaces))
            email = ""
            note = ""
            await load()
        } catch { problem = error.localizedDescription }
    }

    private func remove(_ invitation: Invitation) async {
        do {
            try await api.removeInvitation(invitation.email)
            await load()
        } catch { problem = error.localizedDescription }
    }
}

/// Shown over the app to someone who is signed in but hasn't been invited.
struct NotInvitedView: View {
    @Environment(AppSettings.self) private var settings
    @State private var checking = false

    var body: some View {
        VStack(spacing: 14) {
            Image(systemName: "person.crop.circle.badge.questionmark")
                .font(.system(size: 44, weight: .light))
                .foregroundStyle(Theme.brass)
            Text("You're not on the list yet")
                .font(.title2.weight(.semibold))
                .foregroundStyle(.white)
            Text(settings.notInvited ?? "")
                .font(.subheadline)
                .foregroundStyle(.white.opacity(0.7))
                .multilineTextAlignment(.center)
                .textSelection(.enabled)
            Button { Task { await check() } } label: {
                if checking { ProgressView() } else { Text("Try again") }
            }
            .buttonStyle(.borderedProminent)
            .disabled(checking)
            .padding(.top, 8)
            Button("Sign out") { settings.signOut() }
                .foregroundStyle(.white.opacity(0.6))
        }
        .padding(32)
        .frame(maxWidth: 460)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Theme.ink.ignoresSafeArea())
    }

    /// Asks again; once invited, the app underneath reloads.
    private func check() async {
        checking = true
        defer { checking = false }
        guard let me = await API(settings: settings).me() else { return }
        if me.allowed {
            settings.signedIn()
        } else if let message = me.message {
            settings.notInvited = message
        }
    }
}
