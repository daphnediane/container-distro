/*
 * Copyright (c) 2026 Daphne Pfister
 * SPDX-License-Identifier: BSD-2-Clause
 * See LICENSE file for full license text
 */

import ContainerAPIClient
import ContainerResource
import Foundation
import Logging

private struct BridgeRequest: Decodable {
    let operation: String
    let id: String?
    let force: Bool?
    let exec: ExecRequestPayload?
}

private struct ExecRequestPayload: Codable {
    let containerId: String
    let executable: String
    let arguments: [String]
    let uid: UInt32
    let gid: UInt32
    let environment: [String]
    let workingDirectory: String?
}

private struct EmptyValue: Encodable {}
private struct ErrorPayload: Encodable { let error: String }
private struct ExecResult: Encodable { let exitCode: Int32 }

private struct CliContainer: Encodable {
    let configuration: CliConfiguration
    let status: CliStatus
}

private struct CliConfiguration: Encodable {
    let id: String
    let labels: [String: String]
    let mounts: [CliMount]
    let publishedPorts: [CliPublishedPort]
    let networks: [CliNetworkAttachment]
    let ssh: Bool
    let resources: CliResources
    let image: CliImage
    let platform: CliPlatform
    let creationDate: String
}

private struct CliMount: Encodable {
    let source: String
    let destination: String
    let options: [String]
}

private struct CliPublishedPort: Encodable {
    let hostAddress: String
    let hostPort: UInt16
    let containerPort: UInt16
    let proto: String
}

private struct CliNetworkAttachment: Encodable { let network: String }
private struct CliResources: Encodable {
    let cpus: Int
    let memoryInBytes: UInt64
}
private struct CliImage: Encodable { let reference: String }
private struct CliPlatform: Encodable {
    let architecture: String
    let os: String
}
private struct CliStatus: Encodable {
    let state: String
    let networks: [CliNetworkStatus]
}
private struct CliNetworkStatus: Encodable { let ipv4Address: String }

private func iso8601(_ date: Date) -> String {
    let formatter = ISO8601DateFormatter()
    formatter.formatOptions = [.withInternetDateTime]
    return formatter.string(from: date)
}

private func cliContainer(_ snapshot: ContainerSnapshot) -> CliContainer {
    let configuration = snapshot.configuration
    return CliContainer(
        configuration: CliConfiguration(
            id: configuration.id,
            labels: configuration.labels,
            mounts: configuration.mounts.map {
                CliMount(source: $0.source, destination: $0.destination, options: $0.options)
            },
            publishedPorts: configuration.publishedPorts.map {
                CliPublishedPort(
                    hostAddress: $0.hostAddress.description,
                    hostPort: $0.hostPort,
                    containerPort: $0.containerPort,
                    proto: $0.proto.rawValue
                )
            },
            networks: configuration.networks.map { CliNetworkAttachment(network: $0.network) },
            ssh: configuration.ssh,
            resources: CliResources(
                cpus: configuration.resources.cpus,
                memoryInBytes: configuration.resources.memoryInBytes
            ),
            image: CliImage(reference: configuration.image.reference),
            platform: CliPlatform(
                architecture: configuration.platform.architecture,
                os: configuration.platform.os
            ),
            creationDate: iso8601(configuration.creationDate)
        ),
        status: CliStatus(
            state: snapshot.status.rawValue,
            networks: snapshot.networks.map {
                CliNetworkStatus(ipv4Address: $0.ipv4Address.description)
            }
        )
    )
}

private final class ResultBox<T>: @unchecked Sendable {
    var result: Result<T, any Error>?
}

private func blocking<T>(_ operation: @escaping @Sendable () async throws -> T) throws -> T {
    let semaphore = DispatchSemaphore(value: 0)
    let box = ResultBox<T>()
    Task {
        do {
            box.result = .success(try await operation())
        } catch {
            box.result = .failure(error)
        }
        semaphore.signal()
    }
    semaphore.wait()
    return try box.result!.get()
}

private func encode<T: Encodable>(_ value: T) throws -> String {
    let data = try JSONEncoder().encode(value)
    guard let string = String(data: data, encoding: .utf8) else {
        throw NSError(domain: "ContainerEngineBridge", code: 1, userInfo: [NSLocalizedDescriptionKey: "encoded JSON was not UTF-8"])
    }
    return string
}

private func successEnvelope<T: Encodable>(_ value: T) -> String {
    guard let payload = try? encode(value) else {
        return #"{"ok":false,"error":"bridge failed to encode success payload"}"#
    }
    return #"{"ok":true,"value":\#(payload)}"#
}

private func errorEnvelope(_ error: any Error) -> String {
    errorEnvelope(String(describing: error))
}

private func errorEnvelope(_ message: String) -> String {
    struct Message: Encodable { let value: String }
    guard let encoded = try? JSONEncoder().encode(message), let string = String(data: encoded, encoding: .utf8) else {
        return #"{"ok":false,"error":"bridge failed to encode error message"}"#
    }
    return #"{"ok":false,"error":\#(string)}"#
}

private func resultString<T: Encodable>(_ operation: @escaping @Sendable () async throws -> T) -> String {
    do {
        return successEnvelope(try blocking(operation))
    } catch {
        return errorEnvelope(error)
    }
}

private func cString(_ string: String) -> UnsafeMutablePointer<CChar>? {
    strdup(string)
}

private func cliListFilters() -> ContainerListFilters {
    ContainerListFilters().withoutPlugins([
        ResourcePluginValues.machine,
        ResourcePluginValues.cluster,
    ])
}

private func listContainers() async throws -> [CliContainer] {
    try await ContainerClient().list(filters: cliListFilters()).map(cliContainer)
}

private func startContainer(id: String) async throws -> EmptyValue {
    let client = ContainerClient()
    var environment: [String: String] = [:]
    if let socket = ProcessInfo.processInfo.environment["SSH_AUTH_SOCK"] {
        environment["SSH_AUTH_SOCK"] = socket
    }
    let process = try await client.bootstrap(id: id, stdio: [nil, nil, nil], dynamicEnv: environment)
    do {
        try await process.start()
    } catch {
        try? await client.stop(id: id)
        throw error
    }
    return EmptyValue()
}

private func stopContainer(id: String) async throws -> EmptyValue {
    try await ContainerClient().stop(id: id)
    return EmptyValue()
}

private func deleteContainer(id: String, force: Bool) async throws -> EmptyValue {
    try await ContainerClient().delete(id: id, force: force)
    return EmptyValue()
}

private func execProcess(request: ExecRequestPayload) async throws -> ExecResult {
    let client = ContainerClient()
    let snapshot = try await client.get(id: request.containerId)
    guard snapshot.status == .running else {
        throw NSError(domain: "ContainerEngineBridge", code: 2, userInfo: [NSLocalizedDescriptionKey: "container \(request.containerId) is not running"])
    }
    var configuration = snapshot.configuration.initProcess
    configuration.executable = request.executable
    configuration.arguments = request.arguments
    configuration.terminal = false
    configuration.environment.append(contentsOf: request.environment)
    if let workingDirectory = request.workingDirectory {
        configuration.workingDirectory = workingDirectory
    }
    configuration.user = .id(uid: request.uid, gid: request.gid)

    let io = try ProcessIO.create(tty: false, interactive: false, detach: false)
    defer { try? io.close() }
    let process = try await client.createProcess(
        containerId: request.containerId,
        processId: UUID().uuidString.lowercased(),
        configuration: configuration,
        stdio: io.stdio
    )
    let log = Logger(label: "container-distro.container-engine-bridge")
    let exitCode = try await io.handleProcess(process: process, log: log)
    return ExecResult(exitCode: exitCode)
}

private func missing(_ field: String) -> String {
    errorEnvelope("missing \(field)")
}

@_cdecl("container_engine_bridge_call")
public func containerEngineBridgeCall(_ requestPointer: UnsafePointer<CChar>?) -> UnsafeMutablePointer<CChar>? {
    guard let requestPointer else { return cString(errorEnvelope("missing bridge request")) }
    let requestJSON = String(cString: requestPointer)
    guard let data = requestJSON.data(using: .utf8),
        let request = try? JSONDecoder().decode(BridgeRequest.self, from: data)
    else {
        return cString(errorEnvelope("bridge request is not valid JSON"))
    }

    switch request.operation {
    case "list":
        return cString(resultString { try await listContainers() })
    case "start":
        guard let id = request.id else { return cString(missing("container id")) }
        return cString(resultString { try await startContainer(id: id) })
    case "stop":
        guard let id = request.id else { return cString(missing("container id")) }
        return cString(resultString { try await stopContainer(id: id) })
    case "delete":
        guard let id = request.id else { return cString(missing("container id")) }
        return cString(resultString { try await deleteContainer(id: id, force: request.force ?? false) })
    case "exec":
        guard let exec = request.exec else { return cString(missing("exec request")) }
        return cString(resultString { try await execProcess(request: exec) })
    default:
        return cString(errorEnvelope("unknown bridge operation"))
    }
}

@_cdecl("container_engine_bridge_free")
public func containerEngineBridgeFree(_ pointer: UnsafeMutablePointer<CChar>?) {
    free(pointer)
}
